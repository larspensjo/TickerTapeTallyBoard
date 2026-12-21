use std::collections::{BTreeMap, BTreeSet, VecDeque};

use rust_decimal::Decimal;
use rust_decimal_macros::dec;

use crate::domain::{self, LedgerTransaction, TransactionKind};
use crate::import::core::outcome::{
    InstrumentKey, MappedRow, PreparedImport, RowNote, RowOutcome, SourceKindCounts,
};

use super::day_order::stored_trade_errors;
use super::row_identity::RowIdentity;
use super::security_currency::{currency_error, trading_currencies};

const RECONCILIATION_FLOOR_SEK: Decimal = dec!(300);
const RECONCILIATION_RATE: Decimal = dec!(0.01);

/// DB-derived context the pure planner needs.
#[derive(Clone, Debug, Default)]
pub struct PlanContext {
    pub existing_instruments: Vec<ExistingInstrument>,
    pub existing_ledgers: BTreeMap<i64, Vec<LedgerTransaction>>,
    pub max_existing_id: i64,
}

#[derive(Clone, Debug)]
pub struct ExistingInstrument {
    pub id: i64,
    pub exchange: String,
    pub symbol: String,
    pub currency: String,
    pub isin: Option<String>,
}

impl ExistingInstrument {
    pub(crate) fn matches(&self, key: &InstrumentKey) -> bool {
        match (&self.isin, &key.isin) {
            (Some(existing), Some(requested)) => existing.eq_ignore_ascii_case(requested),
            _ => {
                self.exchange.eq_ignore_ascii_case(&key.exchange)
                    && self.symbol.eq_ignore_ascii_case(&key.symbol)
            }
        }
    }

    pub fn asset_key(&self) -> String {
        match &self.isin {
            Some(isin) => isin.clone(),
            None => format!(
                "{}:{}",
                self.exchange.to_lowercase(),
                self.symbol.to_lowercase()
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportPlan {
    pub counts: PlanCounts,
    pub new_instruments: Vec<InstrumentKey>,
    pub assets: Vec<AssetGroup>,
    pub already_imported_assets: Vec<AssetGroup>,
    /// Mapped rows that are NOT already imported. Used by commit_source to write
    /// only genuinely new rows even on append, so the UI and backend agree.
    pub new_mapped_rows: Vec<MappedRow>,
    pub warnings: Vec<RowNote>,
    pub errors: Vec<RowNote>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanCounts {
    pub rows: usize,
    pub buys: usize,
    pub sells: usize,
    pub splits: usize,
    pub dividends: usize,
    pub new_instruments: usize,
    pub skipped: usize,
    pub warnings: usize,
    pub errors: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetGroup {
    pub asset_key: String,
    pub name: String,
    pub currency: String,
    pub buys: usize,
    pub sells: usize,
    pub splits: usize,
    pub dividends: usize,
    pub already_imported_buys: usize,
    pub already_imported_sells: usize,
    pub already_imported_splits: usize,
    pub already_imported_dividends: usize,
    pub default_selected: bool,
    pub skipped_reason: Option<String>,
    pub warnings: Vec<RowNote>,
    pub errors: Vec<RowNote>,
    pub is_new_instrument: bool,
}

pub fn build_plan(prepared: &PreparedImport, ctx: &PlanContext) -> ImportPlan {
    let mut warnings: Vec<RowNote> = Vec::new();
    let mut errors: Vec<RowNote> = Vec::new();
    let mut currency_errors = Vec::new();
    let mut new_instruments: Vec<InstrumentKey> = Vec::new();
    let mut mapped_rows: Vec<MappedRow> = Vec::new();
    let all_mapped_rows: Vec<_> = prepared.mapped_rows().collect();
    let currencies = trading_currencies(&all_mapped_rows, ctx);

    let mut asset_order: Vec<String> = Vec::new();
    let mut assets: BTreeMap<String, AssetGroup> = BTreeMap::new();
    let mut ledgers: BTreeMap<String, Vec<LedgerTransaction>> = BTreeMap::new();
    let mut seeded: BTreeSet<String> = BTreeSet::new();
    let mut skipped = 0usize;

    // Keep the ids so a split conflict can identify the exact matched trade.
    let mut available_matches: BTreeMap<RowIdentity, VecDeque<i64>> = BTreeMap::new();
    for (&id, ledger) in &ctx.existing_ledgers {
        for tx in ledger {
            available_matches
                .entry(RowIdentity::from_ledger(id, tx))
                .or_default()
                .push_back(tx.id);
        }
    }
    let mut listed_trade_ids = BTreeSet::new();

    for (index, outcome) in prepared.outcomes.iter().enumerate() {
        match outcome {
            RowOutcome::Mapped(mapped) => {
                let key = mapped.instrument.asset_key();
                let currency = currencies[&key];
                let group = asset_group_mut(
                    &mut assets,
                    &mut asset_order,
                    &key,
                    Some(&mapped.instrument.name),
                    Some(currency),
                );
                if let Some(error) = currency_error(mapped, currency) {
                    currency_errors.push((key, error));
                }

                // Detect rows already present in the DB by identity.
                let existing_id = ctx
                    .existing_instruments
                    .iter()
                    .find(|e| e.matches(&mapped.instrument))
                    .map(|e| e.id);

                let matched_id = existing_id.and_then(|id| {
                    let identity = RowIdentity::from_proposed(id, &mapped.proposed);
                    available_matches
                        .get_mut(&identity)
                        .and_then(VecDeque::pop_front)
                });

                if let Some(id) = matched_id {
                    listed_trade_ids.insert(id);
                    // Track the row in the preview without adding it to the ledger again.
                    match mapped.proposed.kind {
                        TransactionKind::Buy => group.already_imported_buys += 1,
                        TransactionKind::Sell => group.already_imported_sells += 1,
                        TransactionKind::Split => group.already_imported_splits += 1,
                        TransactionKind::Dividend => group.already_imported_dividends += 1,
                    }
                    continue;
                }

                mapped_rows.push(mapped.clone());
                process_mapped(
                    index,
                    mapped,
                    group,
                    ctx,
                    &mut ledgers,
                    &mut seeded,
                    &mut new_instruments,
                    &mut warnings,
                    &mut errors,
                );
            }
            RowOutcome::Skip {
                asset_key, note, ..
            } => {
                skipped += 1;
                warnings.push(note.clone());
                if let Some(key) = asset_key {
                    let group = asset_group_mut(&mut assets, &mut asset_order, key, None, None);
                    group.warnings.push(note.clone());
                }
            }
            RowOutcome::Excluded {
                asset_key,
                name,
                currency,
                note,
                ..
            } => {
                skipped += 1;
                if let Some(key) = asset_key {
                    let group = asset_group_mut(
                        &mut assets,
                        &mut asset_order,
                        key,
                        name.as_deref(),
                        currencies.get(key).copied().or(currency.as_deref()),
                    );
                    group.skipped_reason = Some(note.message.clone());
                    group.default_selected = false;
                }
            }
            RowOutcome::Error { asset_key, note } => {
                errors.push(note.clone());
                if let Some(key) = asset_key {
                    let group = asset_group_mut(&mut assets, &mut asset_order, key, None, None);
                    group.errors.push(note.clone());
                }
            }
        }
    }

    // Use all_mapped_rows so that duplicate warnings fire even when one of the
    // duplicate pair was already imported (and thus absent from mapped_rows).
    duplicate_row_warnings(&all_mapped_rows, &mut warnings);
    ledger_errors(&mut ledgers, ctx, prepared, &listed_trade_ids, &mut errors);
    attach_asset_notes(&mut assets, &warnings, &errors, &mapped_rows);
    for (key, error) in currency_errors {
        assets
            .get_mut(&key)
            .expect("mapped asset group")
            .errors
            .push(error.clone());
        errors.push(error);
    }

    // A skip reason locks the checkbox, so currency conflicts must stay selectable.
    for group in assets.values_mut() {
        if group.buys + group.sells + group.splits + group.dividends == 0
            && (!group.warnings.is_empty() || !group.errors.is_empty())
            && !group
                .errors
                .iter()
                .any(|error| error.code == "currency_mismatch")
        {
            group.skipped_reason = Some("no writable rows (all skipped)".to_string());
            group.default_selected = false;
        }
    }

    let counts = PlanCounts {
        rows: prepared.counts.rows,
        buys: prepared.counts.buys,
        sells: prepared.counts.sells,
        splits: prepared.counts.splits,
        dividends: prepared.counts.dividends,
        new_instruments: new_instruments.len(),
        skipped,
        warnings: warnings.len(),
        errors: errors.len(),
    };

    // Separate assets: those with zero new rows (all rows already imported) go
    // to already_imported_assets; mixed and fully-new assets stay in assets.
    let mut already_imported_assets: Vec<AssetGroup> = Vec::new();
    let assets: Vec<AssetGroup> = asset_order
        .into_iter()
        .filter_map(|key| {
            let group = assets.remove(&key)?;
            let has_new = group.buys + group.sells + group.splits + group.dividends > 0
                || group.skipped_reason.is_some()
                || !group.warnings.is_empty()
                || !group.errors.is_empty();
            let has_already_imported = group.already_imported_buys
                + group.already_imported_sells
                + group.already_imported_splits
                + group.already_imported_dividends
                > 0;
            if !has_new && has_already_imported {
                already_imported_assets.push(group);
                None
            } else {
                Some(group)
            }
        })
        .collect();

    ImportPlan {
        counts,
        new_instruments,
        assets,
        already_imported_assets,
        new_mapped_rows: mapped_rows,
        warnings,
        errors,
    }
}

/// Determine which export assets are deselected by default, independent of the ledger.
pub fn default_exclusion(prepared: &PreparedImport) -> BTreeSet<String> {
    build_plan(prepared, &PlanContext::default())
        .assets
        .into_iter()
        .filter(|asset| !asset.default_selected)
        .map(|asset| asset.asset_key)
        .collect()
}

/// Remove every outcome for any asset whose key is in `exclude`.
///
/// Mapped rows are filtered by their instrument asset key, while Skip/Error
/// outcomes are filtered by their carried asset key when present. Rows without
/// an asset key stay in place because the caller cannot reliably exclude them.
pub fn exclude_assets(prepared: &PreparedImport, exclude: &BTreeSet<String>) -> PreparedImport {
    let outcomes = prepared
        .outcomes
        .iter()
        .filter(|outcome| match outcome {
            RowOutcome::Mapped(mapped) => !exclude.contains(&mapped.instrument.asset_key()),
            RowOutcome::Skip { asset_key, .. }
            | RowOutcome::Excluded { asset_key, .. }
            | RowOutcome::Error { asset_key, .. } => {
                asset_key.as_ref().is_none_or(|key| !exclude.contains(key))
            }
        })
        .cloned()
        .collect();

    let mut header = prepared.header.clone();
    header
        .asset_source_tallies
        .retain(|key, _| !exclude.contains(key));
    PreparedImport {
        header,
        counts: retained_source_counts(prepared, exclude),
        outcomes,
    }
}

pub fn retained_source_counts(
    prepared: &PreparedImport,
    exclude: &BTreeSet<String>,
) -> SourceKindCounts {
    let mut counts = prepared.counts;
    for tally in exclude
        .iter()
        .filter_map(|key| prepared.header.asset_source_tallies.get(key))
    {
        counts.rows = counts.rows.saturating_sub(tally.counts.rows);
        counts.buys = counts.buys.saturating_sub(tally.counts.buys);
        counts.sells = counts.sells.saturating_sub(tally.counts.sells);
        counts.splits = counts.splits.saturating_sub(tally.counts.splits);
        counts.dividends = counts.dividends.saturating_sub(tally.counts.dividends);
    }
    counts
}

/// Asset keys named by the import, including keys that only appear on a Skip or
/// Error outcome. This lets commit validate `exclude` against the full set of
/// assets the file knows about.
pub fn known_asset_keys(prepared: &PreparedImport) -> BTreeSet<String> {
    prepared
        .outcomes
        .iter()
        .filter_map(|outcome| match outcome {
            RowOutcome::Mapped(mapped) => Some(mapped.instrument.asset_key()),
            RowOutcome::Skip { asset_key, .. }
            | RowOutcome::Excluded { asset_key, .. }
            | RowOutcome::Error { asset_key, .. } => asset_key.clone(),
        })
        .collect()
}

pub(super) fn asset_group_mut<'a>(
    assets: &'a mut BTreeMap<String, AssetGroup>,
    asset_order: &mut Vec<String>,
    key: &str,
    name: Option<&str>,
    currency: Option<&str>,
) -> &'a mut AssetGroup {
    let group = assets.entry(key.to_string()).or_insert_with(|| {
        asset_order.push(key.to_string());
        AssetGroup {
            asset_key: key.to_string(),
            name: key.to_string(),
            currency: String::new(),
            buys: 0,
            sells: 0,
            splits: 0,
            dividends: 0,
            already_imported_buys: 0,
            already_imported_sells: 0,
            already_imported_splits: 0,
            already_imported_dividends: 0,
            default_selected: true,
            skipped_reason: None,
            warnings: Vec::new(),
            errors: Vec::new(),
            is_new_instrument: false,
        }
    });

    if let Some(name) = name.filter(|value| !value.trim().is_empty()) {
        group.name = name.to_string();
    }
    if let Some(currency) = currency.filter(|_| group.currency.is_empty()) {
        group.currency = currency.to_string();
    }

    group
}

#[allow(clippy::too_many_arguments)]
fn process_mapped(
    index: usize,
    mapped: &MappedRow,
    group: &mut AssetGroup,
    ctx: &PlanContext,
    ledgers: &mut BTreeMap<String, Vec<LedgerTransaction>>,
    seeded: &mut BTreeSet<String>,
    new_instruments: &mut Vec<InstrumentKey>,
    warnings: &mut Vec<RowNote>,
    errors: &mut Vec<RowNote>,
) {
    let key = &group.asset_key;

    match mapped.proposed.kind {
        TransactionKind::Buy => group.buys += 1,
        TransactionKind::Sell => group.sells += 1,
        TransactionKind::Split => group.splits += 1,
        TransactionKind::Dividend => group.dividends += 1,
    }

    if let Some(existing) = ctx
        .existing_instruments
        .iter()
        .find(|instrument| instrument.matches(&mapped.instrument))
    {
        if seeded.insert(key.clone()) {
            ledgers.insert(
                key.clone(),
                ctx.existing_ledgers
                    .get(&existing.id)
                    .cloned()
                    .unwrap_or_default(),
            );
        }
    } else {
        seeded.insert(key.clone());
        ledgers.entry(key.clone()).or_default();
        if mapped.proposed.kind != TransactionKind::Split && !group.is_new_instrument {
            let mut instrument = mapped.instrument.clone();
            instrument.currency.clone_from(&group.currency);
            new_instruments.push(instrument);
            group.is_new_instrument = true;
        }
    }

    match domain::validate(&mapped.proposed) {
        Ok(signed) => {
            let provisional_id = ctx.max_existing_id + 1 + index as i64;
            ledgers
                .entry(key.clone())
                .or_default()
                .push(LedgerTransaction {
                    id: provisional_id,
                    trade_date: mapped.proposed.trade_date,
                    kind: mapped.proposed.kind,
                    quantity: signed,
                    price: mapped.proposed.price,
                    dividend_per_share: mapped.proposed.dividend_per_share,
                    fx_rate_to_base: mapped.proposed.fx_rate_to_base,
                    brokerage_base: mapped.proposed.brokerage_base.unwrap_or(Decimal::ZERO),
                });
            if mapped.fx_warning {
                warnings.push(RowNote {
                    row: Some(mapped.source_row_number),
                    code: "missing_fx",
                    message: "Exchange Rate blank or non-positive; SEK base unavailable"
                        .to_string(),
                });
            }
            reconciliation_warning(signed, mapped, warnings);
        }
        Err(validation) => errors.push(RowNote {
            row: Some(mapped.source_row_number),
            code: validation.code(),
            message: validation.message().to_string(),
        }),
    }
}

pub(super) fn reconciliation_warning(signed: i64, mapped: &MappedRow, warnings: &mut Vec<RowNote>) {
    if mapped.proposed.kind == TransactionKind::Dividend {
        warnings.extend(super::dividend_reconciliation::amount_warning(
            mapped,
            mapped.proposed.fx_rate_to_base,
        ));
        return;
    }
    if !matches!(
        mapped.proposed.kind,
        TransactionKind::Buy | TransactionKind::Sell
    ) {
        return;
    }
    let (Some(fx), Some(price), Some(source_value)) = (
        mapped.proposed.fx_rate_to_base,
        mapped.proposed.price,
        mapped.source_value,
    ) else {
        return;
    };

    let signed_native_gross = Decimal::from(signed) * price;
    let brokerage = mapped.proposed.brokerage_base.unwrap_or(Decimal::ZERO);
    let derived = signed_native_gross * fx + brokerage;
    let residual = (source_value - derived).abs();
    let threshold = reconciliation_threshold(source_value);
    if residual > threshold {
        warnings.push(RowNote {
            row: Some(mapped.source_row_number),
            code: "reconciliation_residual",
            message: format!(
                "derived SEK off by {} (> {})",
                residual.round_dp(2),
                threshold.round_dp(2)
            ),
        });
    }
}

fn reconciliation_threshold(source_value: Decimal) -> Decimal {
    let proportional = RECONCILIATION_RATE * source_value.abs();
    proportional.max(RECONCILIATION_FLOOR_SEK)
}

pub(super) fn duplicate_row_warnings(mapped: &[&MappedRow], warnings: &mut Vec<RowNote>) {
    type DuplicateKey = (
        String,
        &'static str,
        String,
        i64,
        Option<Decimal>,
        Option<Decimal>,
    );

    let mut groups: BTreeMap<DuplicateKey, Vec<usize>> = BTreeMap::new();
    for row in mapped {
        groups
            .entry((
                row.instrument.asset_key(),
                row.proposed.kind.as_db_str(),
                row.proposed.trade_date.to_string(),
                row.proposed.quantity,
                row.proposed.price,
                row.source_value,
            ))
            .or_default()
            .push(row.source_row_number);
    }

    for rows in groups.values().filter(|rows| rows.len() > 1) {
        warnings.push(RowNote {
            row: rows.first().copied(),
            code: "duplicate_row",
            message: format!("identical row appears {} times", rows.len()),
        });
    }
}

fn ledger_errors(
    ledgers: &mut BTreeMap<String, Vec<LedgerTransaction>>,
    ctx: &PlanContext,
    prepared: &PreparedImport,
    listed_trade_ids: &BTreeSet<i64>,
    errors: &mut Vec<RowNote>,
) {
    let mapped_row = |id| {
        prepared
            .outcomes
            .get((id - ctx.max_existing_id - 1) as usize)
            .and_then(|outcome| match outcome {
                RowOutcome::Mapped(mapped) => Some(mapped),
                _ => None,
            })
    };
    for ledger in ledgers.values_mut() {
        ledger.sort_by_key(|tx| (tx.trade_date, tx.id));
        errors.extend(stored_trade_errors(
            ledger,
            ctx.max_existing_id,
            listed_trade_ids,
            mapped_row,
        ));
        if let Err(ledger_error) = domain::derive_position(ledger) {
            let id = ledger_error.transaction_id();
            let row = if id > ctx.max_existing_id {
                mapped_row(id).map(|mapped| mapped.source_row_number)
            } else {
                None
            };
            errors.push(RowNote {
                row,
                code: ledger_error.code(),
                message: ledger_message(ledger_error),
            });
        }
    }
}

fn attach_asset_notes(
    assets: &mut BTreeMap<String, AssetGroup>,
    warnings: &[RowNote],
    errors: &[RowNote],
    mapped: &[MappedRow],
) {
    let row_to_asset: BTreeMap<usize, String> = mapped
        .iter()
        .map(|mapped| (mapped.source_row_number, mapped.instrument.asset_key()))
        .collect();

    for note in warnings {
        if let Some(asset_key) = note.row.and_then(|row| row_to_asset.get(&row)) {
            if let Some(group) = assets.get_mut(asset_key) {
                group.warnings.push(note.clone());
            }
        }
    }

    for note in errors {
        if let Some(asset_key) = note.row.and_then(|row| row_to_asset.get(&row)) {
            if let Some(group) = assets.get_mut(asset_key) {
                group.errors.push(note.clone());
            }
        }
    }
}

pub(super) fn ledger_message(error: crate::domain::LedgerError) -> String {
    use crate::domain::LedgerError::*;

    match error {
        SellExceedsPosition {
            available,
            requested,
            ..
        } => format!("Sell of {requested} exceeds available position of {available}."),
        SplitWithoutPosition { .. } => "A split requires an existing position.".to_string(),
        SplitDrivesNonPositive {
            resulting_quantity, ..
        } => format!("Split would drive the position to {resulting_quantity}."),
        BuyMissingPrice { .. } => "A buy requires a native price.".to_string(),
        SellMissingPrice { .. } => "A sell requires a native price.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{build_plan, default_exclusion, ExistingInstrument, PlanContext};
    use crate::domain::{LedgerTransaction, TransactionKind};
    use crate::import::core::outcome::{RowNote, RowOutcome};
    use crate::import::sharesight::adapter::to_prepared;
    use crate::import::sharesight::parser::parse_report;
    use chrono::NaiveDate;
    use rust_decimal_macros::dec;
    use std::collections::{BTreeMap, BTreeSet};

    const BUY_ONLY: &str = concat!(
        "P - All Trades Report between 2025-06-12 and 2026-06-12\n",
        "Market,Code,Name,Type,Date,Quantity,Price,Instrument Currency,Cost base per share (SEK),Brokerage,Brokerage Currency,Exchange Rate,Value,,Comments\n",
        "NASDAQ,MSFT,Microsoft,Buy,12/06/2026,10,\"12,50\",USD,\"0,00\",\"9,60\",SEK,\"0,100000\",\"1259,60\",All Trades,\n",
    );

    const FRESH: &str = concat!(
        "P - All Trades Report between 2025-06-12 and 2026-06-12\n",
        "Market,Code,Name,Type,Date,Quantity,Price,Instrument Currency,Cost base per share (SEK),Brokerage,Brokerage Currency,Exchange Rate,Value,,Comments\n",
        "NASDAQ,MSFT,Microsoft,Buy,12/06/2026,10,\"12,50\",USD,\"0,00\",\"9,60\",SEK,\"0,100000\",\"1259,60\",All Trades,\n",
        "NASDAQ,MSFT,Microsoft,Sell,13/06/2026,\u{2212}4,\"12,60\",USD,\"0,00\",\"0,00\",SEK,\"0,100000\",\"\u{2212}504,00\",All Trades,\n",
    );

    fn plan_for(csv: &str, ctx: PlanContext) -> super::ImportPlan {
        let report = parse_report(csv.as_bytes()).expect("parses");
        let prepared = to_prepared(&report);
        build_plan(&prepared, &ctx)
    }

    #[test]
    fn default_exclusion_keeps_writable_assets_selected() {
        let report = parse_report(BUY_ONLY.as_bytes()).expect("parses");
        let mut prepared = to_prepared(&report);
        prepared.outcomes.extend([
            RowOutcome::Skip {
                asset_key: Some("nasdaq:msft".into()),
                kind_and_date: None,
                note: RowNote {
                    row: Some(3),
                    code: "unsupported_type",
                    message: "Unsupported transaction".into(),
                },
            },
            RowOutcome::Error {
                asset_key: Some("nasdaq:error".into()),
                note: RowNote {
                    row: Some(4),
                    code: "invalid_row",
                    message: "Invalid transaction".into(),
                },
            },
            RowOutcome::Excluded {
                asset_key: Some("nasdaq:locked".into()),
                name: None,
                currency: None,
                kind_and_date: None,
                note: RowNote {
                    row: Some(5),
                    code: "fractional_fund_excluded",
                    message: "Fractional quantity".into(),
                },
            },
        ]);

        assert_eq!(
            default_exclusion(&prepared),
            BTreeSet::from(["nasdaq:error".into(), "nasdaq:locked".into()])
        );
    }

    #[test]
    fn fresh_portfolio_counts_new_instrument_and_no_errors() {
        let plan = plan_for(FRESH, PlanContext::default());
        assert_eq!(plan.counts.rows, 2);
        assert_eq!(plan.counts.buys, 1);
        assert_eq!(plan.counts.sells, 1);
        assert_eq!(plan.counts.new_instruments, 1);
        assert_eq!(plan.counts.errors, 0);
    }

    #[test]
    fn oversell_is_a_hard_error() {
        let oversell = FRESH.replace("Buy,12/06/2026,10", "Buy,12/06/2026,2");
        let plan = plan_for(&oversell, PlanContext::default());
        assert!(plan
            .errors
            .iter()
            .any(|e| e.code == "sell_exceeds_position"));
    }

    #[test]
    fn currency_mismatch_against_existing_instrument_is_an_error() {
        let ctx = PlanContext {
            existing_instruments: vec![ExistingInstrument {
                id: 1,
                exchange: "NASDAQ".into(),
                symbol: "MSFT".into(),
                currency: "EUR".into(),
                isin: None,
            }],
            existing_ledgers: BTreeMap::new(),
            max_existing_id: 0,
        };
        let plan = plan_for(FRESH, ctx);
        assert!(plan.errors.iter().any(|e| e.code == "currency_mismatch"));
        assert_eq!(plan.counts.new_instruments, 0);
    }

    #[test]
    fn provisional_ids_sort_imported_rows_after_existing_same_day_rows() {
        let existing = LedgerTransaction {
            id: 5,
            trade_date: NaiveDate::from_ymd_opt(2026, 6, 12).unwrap(),
            kind: TransactionKind::Buy,
            quantity: 4,
            price: Some(dec!(10)),
            dividend_per_share: None,
            fx_rate_to_base: Some(dec!(1)),
            brokerage_base: dec!(0),
        };
        let mut ledgers = BTreeMap::new();
        ledgers.insert(1, vec![existing]);
        let csv = concat!(
            "P - All Trades Report between 2025-06-12 and 2026-06-12\n",
            "Market,Code,Name,Type,Date,Quantity,Price,Instrument Currency,Cost base per share (SEK),Brokerage,Brokerage Currency,Exchange Rate,Value,,Comments\n",
            "NASDAQ,MSFT,Microsoft,Sell,12/06/2026,\u{2212}4,\"10,00\",USD,\"0,00\",\"0,00\",SEK,\"1,000000\",\"\u{2212}40,00\",All Trades,\n",
        );
        let ctx = PlanContext {
            existing_instruments: vec![ExistingInstrument {
                id: 1,
                exchange: "NASDAQ".into(),
                symbol: "MSFT".into(),
                currency: "USD".into(),
                isin: None,
            }],
            existing_ledgers: ledgers,
            max_existing_id: 5,
        };
        let plan = plan_for(csv, ctx);
        assert_eq!(
            plan.counts.errors, 0,
            "imported sell after existing buy must validate"
        );
    }

    #[test]
    fn reconciliation_residual_over_threshold_warns() {
        let off = FRESH.replace("\"1259,60\"", "\"9999,00\"");
        let plan = plan_for(&off, PlanContext::default());
        assert!(plan
            .warnings
            .iter()
            .any(|w| w.code == "reconciliation_residual"));
    }

    #[test]
    fn identical_rows_warn_as_duplicate() {
        let csv = concat!(
            "P - All Trades Report between 2025-06-12 and 2026-06-12\n",
            "Market,Code,Name,Type,Date,Quantity,Price,Instrument Currency,Cost base per share (SEK),Brokerage,Brokerage Currency,Exchange Rate,Value,,Comments\n",
            "NASDAQ,MSFT,Microsoft,Buy,12/06/2026,10,\"12,50\",USD,\"0,00\",\"0,00\",SEK,\"0,100000\",\"1250,00\",All Trades,\n",
            "NASDAQ,MSFT,Microsoft,Buy,12/06/2026,10,\"12,50\",USD,\"0,00\",\"0,00\",SEK,\"0,100000\",\"1250,00\",All Trades,\n",
        );
        let plan = plan_for(csv, PlanContext::default());
        assert!(plan
            .warnings
            .iter()
            .any(|w| { w.code == "duplicate_row" && w.row == Some(3) && w.message.contains("2") }));
    }

    #[test]
    fn distinct_same_day_fills_do_not_warn() {
        let csv = concat!(
            "P - All Trades Report between 2025-06-12 and 2026-06-12\n",
            "Market,Code,Name,Type,Date,Quantity,Price,Instrument Currency,Cost base per share (SEK),Brokerage,Brokerage Currency,Exchange Rate,Value,,Comments\n",
            "NASDAQ,MSFT,Microsoft,Buy,12/06/2026,10,\"12,50\",USD,\"0,00\",\"0,00\",SEK,\"0,100000\",\"1250,00\",All Trades,\n",
            "NASDAQ,MSFT,Microsoft,Buy,12/06/2026,2,\"12,55\",USD,\"0,00\",\"0,00\",SEK,\"0,100000\",\"251,00\",All Trades,\n",
        );
        let plan = plan_for(csv, PlanContext::default());
        assert!(
            !plan.warnings.iter().any(|w| w.code == "duplicate_row"),
            "distinct fills must not be flagged as duplicates"
        );
    }

    #[test]
    fn already_imported_buy_moves_to_already_imported_assets() {
        // Existing ledger has a buy for MSFT (qty 10, price 12.50)
        let existing_tx = LedgerTransaction {
            id: 1,
            trade_date: NaiveDate::from_ymd_opt(2026, 6, 12).unwrap(),
            kind: TransactionKind::Buy,
            quantity: 10,
            price: Some(dec!(12.50)),
            dividend_per_share: None,
            fx_rate_to_base: Some(dec!(0.1)),
            brokerage_base: dec!(9.60),
        };
        let mut existing_ledgers = BTreeMap::new();
        existing_ledgers.insert(1, vec![existing_tx]);
        let ctx = PlanContext {
            existing_instruments: vec![ExistingInstrument {
                id: 1,
                exchange: "NASDAQ".into(),
                symbol: "MSFT".into(),
                currency: "USD".into(),
                isin: None,
            }],
            existing_ledgers,
            max_existing_id: 1,
        };
        // CSV contains only that same buy (BUY_ONLY, not FRESH which also has a sell)
        let plan = plan_for(BUY_ONLY, ctx);
        // The buy row is already imported — so no new assets
        assert_eq!(plan.assets.len(), 0, "no new assets expected");
        assert_eq!(plan.already_imported_assets.len(), 1);
        let group = &plan.already_imported_assets[0];
        assert_eq!(group.already_imported_buys, 1);
        assert_eq!(group.buys, 0);
        assert_eq!(plan.counts.errors, 0);
    }

    #[test]
    fn mixed_asset_has_already_imported_counts_and_no_position_error() {
        // Existing ledger: buy of 10 MSFT at 12.50
        let existing_tx = LedgerTransaction {
            id: 1,
            trade_date: NaiveDate::from_ymd_opt(2026, 6, 12).unwrap(),
            kind: TransactionKind::Buy,
            quantity: 10,
            price: Some(dec!(12.50)),
            dividend_per_share: None,
            fx_rate_to_base: Some(dec!(0.1)),
            brokerage_base: dec!(9.60),
        };
        let mut existing_ledgers = BTreeMap::new();
        existing_ledgers.insert(1, vec![existing_tx]);
        let ctx = PlanContext {
            existing_instruments: vec![ExistingInstrument {
                id: 1,
                exchange: "NASDAQ".into(),
                symbol: "MSFT".into(),
                currency: "USD".into(),
                isin: None,
            }],
            existing_ledgers,
            max_existing_id: 1,
        };
        // FRESH contains: buy 10 @ 12.50, sell 4 @ 12.60 — buy is already imported,
        // sell is new but valid because the existing ledger covers the position.
        let plan = plan_for(FRESH, ctx);
        assert_eq!(
            plan.already_imported_assets.len(),
            0,
            "mixed asset stays in main list"
        );
        assert_eq!(plan.assets.len(), 1);
        let group = &plan.assets[0];
        assert_eq!(
            group.already_imported_buys, 1,
            "buy counted as already imported"
        );
        assert_eq!(group.sells, 1, "sell is new");
        assert_eq!(
            plan.counts.errors, 0,
            "no position error: existing ledger covers the sell"
        );
    }

    #[test]
    fn two_identical_existing_entries_matched_independently() {
        // Two identical buys in the existing ledger (legitimately same-day same-price fills)
        let tx = LedgerTransaction {
            id: 1,
            trade_date: NaiveDate::from_ymd_opt(2026, 6, 12).unwrap(),
            kind: TransactionKind::Buy,
            quantity: 10,
            price: Some(dec!(12.50)),
            dividend_per_share: None,
            fx_rate_to_base: Some(dec!(0.1)),
            brokerage_base: dec!(9.60),
        };
        let tx2 = LedgerTransaction {
            id: 2,
            ..tx.clone()
        };
        let mut existing_ledgers = BTreeMap::new();
        existing_ledgers.insert(1, vec![tx, tx2]);
        let ctx = PlanContext {
            existing_instruments: vec![ExistingInstrument {
                id: 1,
                exchange: "NASDAQ".into(),
                symbol: "MSFT".into(),
                currency: "USD".into(),
                isin: None,
            }],
            existing_ledgers,
            max_existing_id: 2,
        };
        // FRESH has: buy 10 @ 12.50, sell 4 @ 12.60. The buy matches one existing entry.
        // The second existing buy + the sell: position = 10 + 10 - 4 = 16 → no error.
        let plan = plan_for(FRESH, ctx);
        assert_eq!(plan.already_imported_assets.len(), 0);
        let group = &plan.assets[0];
        assert_eq!(group.already_imported_buys, 1);
        assert_eq!(group.sells, 1);
        assert_eq!(plan.counts.errors, 0);
    }

    #[test]
    fn sharesight_adapter_turns_report_into_prepared_import() {
        let report = parse_report(FRESH.as_bytes()).expect("parse");
        let prepared = to_prepared(&report);
        assert_eq!(prepared.counts.rows, 2);
        assert!(prepared
            .outcomes
            .iter()
            .all(|outcome| matches!(outcome, RowOutcome::Mapped(_))));
        assert_eq!(prepared.counts.dividends, 0);
        assert_eq!(
            prepared.header.title,
            "All Trades Report between 2025-06-12 and 2026-06-12"
        );
    }

    #[test]
    fn dividend_only_asset_with_fx_warning_stays_selectable() {
        use crate::domain::ProposedTransaction;
        use crate::import::core::outcome::{
            InstrumentKey, MappedRow, PlanHeader, PreparedImport, SourceKindCounts,
        };

        let date = NaiveDate::from_ymd_opt(2026, 5, 20).unwrap();
        let dividend = MappedRow {
            source_row_number: 2,
            instrument: InstrumentKey {
                exchange: "AVANZA".into(),
                symbol: "NL0010273215".into(),
                name: "ASML".into(),
                currency: "EUR".into(),
                isin: Some("NL0010273215".into()),
            },
            proposed: ProposedTransaction {
                kind: TransactionKind::Dividend,
                trade_date: date,
                quantity: 4,
                price: None,
                dividend_per_share: Some(dec!(6.40)),
                currency: Some("EUR".into()),
                fx_rate_to_base: None,
                brokerage_base: None,
            },
            source_value: Some(dec!(25)),
            source_currency: Some("EUR".into()),
            note: None,
            fx_warning: true,
            dividend_inputs: None,
        };

        let prepared = PreparedImport {
            header: PlanHeader {
                title: "Avanza All Trades".into(),
                date_from: date,
                date_to: date,
                covered_period: None,
                accounts: Default::default(),
                asset_source_tallies: BTreeMap::new(),
            },
            counts: SourceKindCounts {
                rows: 1,
                dividends: 1,
                ..Default::default()
            },
            outcomes: vec![RowOutcome::Mapped(dividend)],
        };

        let plan = build_plan(&prepared, &PlanContext::default());
        let group = plan
            .assets
            .iter()
            .find(|group| group.asset_key == "NL0010273215")
            .expect("dividend asset group");

        assert_eq!(group.dividends, 1);
        assert!(
            group.skipped_reason.is_none(),
            "dividend-only asset must not be marked as all-skipped"
        );
        assert!(
            group.default_selected,
            "dividend-only asset with an fx warning must stay selectable"
        );
    }
}
