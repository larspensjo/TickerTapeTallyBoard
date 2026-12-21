use std::collections::{BTreeMap, BTreeSet};

use crate::domain::{self, ConvictionLevel, LedgerTransaction, TransactionKind};

use super::conviction_guard::{net_quantity, predicted_quantity_from_ledger, GuardInstrument};
use super::covered_period::{ExportScope, RefreshRefusal};
use super::day_order::stored_trade_errors;
use super::dividend_reconciliation::amount_warning;
use super::outcome::{PreparedImport, RowNote, RowOutcome};
use super::plan::{
    asset_group_mut, duplicate_row_warnings, ledger_message, reconciliation_warning, AssetGroup,
    ExistingInstrument, PlanContext,
};
use super::refresh_diff::{
    build_refresh_diff, RefreshAssetCounts, RefreshDiff, RefreshInputs, RefreshRemoval,
    RemovalLabel, RemovalReason,
};
use super::row_identity::stored_quantity;
use super::security_currency::{currency_error, trading_currencies};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshAssetGroup {
    pub asset: AssetGroup,
    pub counts: RefreshAssetCounts,
    pub has_proposed_change: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefreshPlan {
    excluded: BTreeSet<String>,
    pub scope: ExportScope,
    pub assets: Vec<RefreshAssetGroup>,
    pub already_imported_assets: Vec<RefreshAssetGroup>,
    pub warnings: Vec<RowNote>,
    pub errors: Vec<RowNote>,
    pub changes: Result<RefreshDiff, RefreshRefusal>,
}

impl RefreshPlan {
    /// The selection echoed to the caller is the same selection used by the
    /// diff and its token. A refused refresh has no diff or token.
    pub fn excluded(&self) -> &BTreeSet<String> {
        self.changes
            .as_ref()
            .map_or(&self.excluded, RefreshDiff::excluded)
    }

    pub fn guard_instrument(
        &self,
        asset_key: &str,
        instrument: &ExistingInstrument,
        conviction: ConvictionLevel,
        current_ledger: &[LedgerTransaction],
    ) -> Option<GuardInstrument> {
        let diff = self.changes.as_ref().ok()?;
        let ledger = diff.predicted_ledgers.get(asset_key)?;
        let current_quantity = net_quantity(current_ledger);
        Some(GuardInstrument {
            instrument_id: instrument.id,
            asset_key: asset_key.to_string(),
            symbol: instrument.symbol.clone(),
            conviction,
            current_quantity,
            predicted_quantity: predicted_quantity_from_ledger(ledger),
        })
    }
}

pub fn build_refresh_plan(
    prepared: &PreparedImport,
    ctx: &PlanContext,
    refresh_ctx: &RefreshInputs,
    exclude: &BTreeSet<String>,
) -> RefreshPlan {
    let scope = ExportScope::from_prepared(prepared);
    let changes = build_refresh_diff(prepared, ctx, refresh_ctx, &scope, exclude);
    let all_mapped_rows: Vec<_> = prepared.mapped_rows().collect();
    let currencies = trading_currencies(&all_mapped_rows, ctx);
    let mut groups = BTreeMap::new();
    let mut order = Vec::new();
    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    let mut mapped_rows = Vec::new();
    let mut rows_by_number = BTreeMap::new();
    for outcome in &prepared.outcomes {
        match outcome {
            RowOutcome::Mapped(row) => {
                let key = row.instrument.asset_key();
                let currency = currencies[&key];
                let group = asset_group_mut(
                    &mut groups,
                    &mut order,
                    &key,
                    Some(&row.instrument.name),
                    Some(currency),
                );
                if !exclude.contains(&key) {
                    if let Some(error) = currency_error(row, currency) {
                        group.errors.push(error.clone());
                        errors.push(error);
                    }
                    rows_by_number.insert(row.source_row_number, (key, row));
                    mapped_rows.push(row);
                }
            }
            RowOutcome::Skip {
                asset_key, note, ..
            } => {
                if let Some(key) = asset_key {
                    let group = asset_group_mut(&mut groups, &mut order, key, None, None);
                    group.warnings.push(note.clone());
                }
                if selected(asset_key, exclude) {
                    warnings.push(note.clone());
                }
            }
            RowOutcome::Excluded {
                asset_key,
                name,
                currency,
                note,
                ..
            } => {
                if let Some(key) = asset_key {
                    let group = asset_group_mut(
                        &mut groups,
                        &mut order,
                        key,
                        name.as_deref(),
                        currencies.get(key).copied().or(currency.as_deref()),
                    );
                    group.skipped_reason = Some(note.message.clone());
                    group.default_selected = false;
                }
            }
            RowOutcome::Error { asset_key, note } => {
                if let Some(key) = asset_key {
                    let group = asset_group_mut(&mut groups, &mut order, key, None, None);
                    group.errors.push(note.clone());
                }
                if selected(asset_key, exclude) {
                    errors.push(note.clone());
                }
            }
        }
    }

    let mut mapped_warnings = Vec::new();
    duplicate_row_warnings(&mapped_rows, &mut mapped_warnings);
    if let Ok(diff) = &changes {
        let matched_kinds = diff
            .kept
            .iter()
            .filter_map(|row| {
                row.matched_source_row
                    .map(|_| (&row.asset_key, row.row.0.ledger.kind))
            })
            .chain(
                diff.matched_to_other
                    .iter()
                    .map(|row| (&row.asset_key, row.row.0.ledger.kind)),
            );
        for (key, kind) in matched_kinds {
            if let Some(group) = groups.get_mut(key) {
                count_kind(group, kind, true);
            }
        }
        for insert in &diff.inserts {
            if let Some(group) = groups.get_mut(&insert.asset_key) {
                count_kind(group, insert.row.proposed.kind, false);
                group.is_new_instrument |= insert.instrument_id.is_none();
            }
            if let Err(validation) = domain::validate(&insert.row.proposed) {
                let error = RowNote {
                    row: Some(insert.row.source_row_number),
                    code: validation.code(),
                    message: validation.message().to_string(),
                };
                if let Some(group) = groups.get_mut(&insert.asset_key) {
                    group.errors.push(error.clone());
                }
                errors.push(error);
            }
            if insert.row.fx_warning {
                mapped_warnings.push(RowNote {
                    row: Some(insert.row.source_row_number),
                    code: "missing_fx",
                    message: "Exchange Rate blank or non-positive; SEK base unavailable"
                        .to_string(),
                });
            }
            reconciliation_warning(
                stored_quantity(&insert.row.proposed),
                &insert.row,
                &mut mapped_warnings,
            );
        }
        for fill in diff
            .fills
            .iter()
            .filter(|fill| fill.row.0.ledger.kind == TransactionKind::Dividend)
        {
            // Fills come only from rows of selected securities, which are all in
            // `rows_by_number`; a miss would mean the two filters drifted apart.
            debug_assert!(rows_by_number.contains_key(&fill.source_row_number));
            if let Some((_, row)) = rows_by_number.get(&fill.source_row_number) {
                mapped_warnings.extend(amount_warning(row, Some(fill.fx_rate_to_base)));
            }
        }
        let provisional_rows: BTreeMap<_, _> = diff
            .inserts
            .iter()
            .map(|insert| (insert.provisional_id, &insert.row))
            .collect();
        let listed_trade_ids = diff
            .kept
            .iter()
            .filter(|kept| kept.matched_source_row.is_some())
            .map(|kept| kept.row.0.ledger.id)
            .chain(
                diff.matched_to_other
                    .iter()
                    .map(|matched| matched.row.0.ledger.id),
            )
            .collect();
        for (key, ledger) in &diff.predicted_ledgers {
            let split_errors = stored_trade_errors(
                ledger,
                refresh_ctx.max_existing_id,
                &listed_trade_ids,
                |id| provisional_rows.get(&id).copied(),
            );
            if let Some(group) = groups.get_mut(key) {
                group.errors.extend(split_errors.iter().cloned());
            }
            errors.extend(split_errors);
            if let Err(error) = domain::derive_position(ledger) {
                let note = RowNote {
                    row: provisional_rows
                        .get(&error.transaction_id())
                        .map(|row| row.source_row_number),
                    code: error.code(),
                    message: ledger_message(error),
                };
                if let Some(group) = groups.get_mut(key) {
                    group.errors.push(note.clone());
                }
                errors.push(note);
            }
        }
        for (key, note) in change_warnings(diff, &groups) {
            if let Some(group) = groups.get_mut(key) {
                group.warnings.push(note.clone());
            }
            warnings.push(note);
        }
    }
    for note in mapped_warnings {
        if let Some(group) = note
            .row
            .and_then(|row| rows_by_number.get(&row))
            .and_then(|(key, _)| groups.get_mut(key))
        {
            group.warnings.push(note.clone());
        }
        warnings.push(note);
    }

    let mut assets = Vec::new();
    let mut already_imported_assets = Vec::new();
    for key in order {
        let mut asset = groups
            .remove(&key)
            .expect("group recorded in display order");
        let counts = changes
            .as_ref()
            .ok()
            .and_then(|diff| diff.per_asset.get(&key))
            .cloned()
            .unwrap_or_default();
        let has_proposed_change = counts.has_proposed_change();
        if has_proposed_change {
            asset.default_selected = true;
            asset.skipped_reason = None;
        } else if !currencies.contains_key(&key) && asset.skipped_reason.is_none() {
            asset.skipped_reason = Some("no writable rows (all skipped)".to_string());
            asset.default_selected = false;
        }
        let group = RefreshAssetGroup {
            asset,
            counts,
            has_proposed_change,
        };
        if !has_proposed_change
            && group.asset.errors.is_empty()
            && group.counts.already_imported > 0
        {
            already_imported_assets.push(group);
        } else {
            assets.push(group);
        }
    }

    RefreshPlan {
        scope,
        excluded: exclude.clone(),
        assets,
        already_imported_assets,
        warnings,
        errors,
        changes,
    }
}

fn selected(asset_key: &Option<String>, exclude: &BTreeSet<String>) -> bool {
    asset_key.as_ref().is_none_or(|key| !exclude.contains(key))
}

fn count_kind(group: &mut AssetGroup, kind: TransactionKind, already_imported: bool) {
    let count = match (kind, already_imported) {
        (TransactionKind::Buy, false) => &mut group.buys,
        (TransactionKind::Sell, false) => &mut group.sells,
        (TransactionKind::Split, false) => &mut group.splits,
        (TransactionKind::Dividend, false) => &mut group.dividends,
        (TransactionKind::Buy, true) => &mut group.already_imported_buys,
        (TransactionKind::Sell, true) => &mut group.already_imported_sells,
        (TransactionKind::Split, true) => &mut group.already_imported_splits,
        (TransactionKind::Dividend, true) => &mut group.already_imported_dividends,
    };
    *count += 1;
}

fn change_warnings<'a>(
    diff: &'a RefreshDiff,
    groups: &BTreeMap<String, AssetGroup>,
) -> Vec<(&'a str, RowNote)> {
    let mut warnings = Vec::new();
    for (key, counts) in &diff.per_asset {
        let count = counts.will_remove;
        if count > 0 {
            let noun = if count == 1 { "row" } else { "rows" };
            warnings.push((
                key.as_str(),
                RowNote {
                    row: None,
                    code: "will_be_removed",
                    message: format!("Remove {count} {noun} Avanza no longer lists."),
                },
            ));
        }
    }
    for removal in &diff.removals {
        let ledger = &removal.row.0.ledger;
        let key = removal.asset_key.as_str();
        if let RemovalReason::Redated {
            new_date,
            new_source_row,
        } = removal.reason
        {
            let (code, message) = if new_date == ledger.trade_date {
                (
                    "updated_by_avanza",
                    format!(
                        "Avanza updated {} of {} on {}.",
                        ledger.kind.as_db_str(),
                        ledger.quantity.unsigned_abs(),
                        ledger.trade_date,
                    ),
                )
            } else {
                (
                    "redated_by_avanza",
                    format!(
                        "Avanza re-dated {} of {} from {} to {new_date}.",
                        ledger.kind.as_db_str(),
                        ledger.quantity.unsigned_abs(),
                        ledger.trade_date,
                    ),
                )
            };
            warnings.push((
                key,
                RowNote {
                    row: Some(new_source_row),
                    code,
                    message,
                },
            ));
        }
        for label in &removal.labels {
            let code = match label {
                RemovalLabel::PossiblyRedated => "possibly_redated",
                RemovalLabel::LikelyEarlierRedateTwin => "likely_earlier_redate_twin",
                RemovalLabel::DividendRestatedByAvanza => "dividend_restated_by_avanza",
                RemovalLabel::DividendShareCountFromFile => {
                    let name = groups.get(key).map_or(key, |group| group.name.as_str());
                    warnings.push((key, dividend_restatement_warning(removal, name)));
                    continue;
                }
            };
            warnings.push((
                key,
                RowNote {
                    row: None,
                    code,
                    message: format!(
                        "{} on {} is {}.",
                        ledger.kind.as_db_str(),
                        ledger.trade_date,
                        label.text(),
                    ),
                },
            ));
        }
    }
    warnings
}

fn dividend_restatement_warning(removal: &RefreshRemoval, name: &str) -> RowNote {
    let ledger = &removal.row.0.ledger;
    let candidates = removal
        .restated_by
        .iter()
        .map(|candidate| {
            let source_row = candidate.source_row_number;
            let shares = share_count_text(candidate.share_count);
            let origin = if candidate.count_from_file {
                " counted from this file only"
            } else {
                ""
            };
            format!("export row {source_row} has {shares}{origin}")
        })
        .collect::<Vec<_>>()
        .join(", and ");
    RowNote {
        row: None,
        code: "dividend_share_count_from_file",
        message: format!(
            "Dividend for {name} on {}. The ledger's row has {}. In this export, {candidates}. The ledger's row may be the right one. Deselect this security to keep it.",
            ledger.trade_date,
            share_count_text(ledger.quantity),
        ),
    }
}

fn share_count_text(count: i64) -> String {
    let noun = if count == 1 { "share" } else { "shares" };
    format!("{count} {noun}")
}
