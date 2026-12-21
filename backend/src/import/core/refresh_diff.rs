use std::collections::{BTreeMap, BTreeSet, VecDeque};

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::domain::{LedgerTransaction, TransactionKind};

use super::covered_period::{refresh_refusal, CoveredPeriod, ExportScope, RefreshRefusal};
use super::outcome::{MappedRow, PreparedImport, RowOutcome};
use super::plan::{ExistingInstrument, PlanContext};
use super::row_identity::{stored_quantity, RowIdentity};

mod change_token;
mod redates;

use redates::{classify_unmatched, is_unreadable};

/// Stored fields carried across the database boundary, including the fields
/// outside import identity. The optional brokerage preserves NULL vs zero.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredRow {
    pub instrument_id: i64,
    pub ledger: LedgerTransaction,
    pub currency: Option<String>,
    pub brokerage: Option<Decimal>,
    pub brokerage_currency: Option<String>,
    pub source_value: Option<Decimal>,
    pub source_currency: Option<String>,
    pub note: Option<String>,
    pub import_batch_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatchRow(pub StoredRow);

#[derive(Clone, Debug, PartialEq)]
pub struct OtherRow(pub StoredRow);

#[derive(Clone, Debug, Default)]
pub struct RefreshInputs {
    pub batch_id: i64,
    pub batch_rows: Vec<BatchRow>,
    pub other_rows: Vec<OtherRow>,
    pub max_existing_id: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeepReason {
    Deselected,
    Unmentioned,
    AbsentKind,
    Matched,
    Unreadable,
    OutOfPeriod,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeptRow {
    pub row: BatchRow,
    pub asset_key: String,
    pub reason: KeepReason,
    pub matched_source_row: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OtherMatch {
    pub row: OtherRow,
    pub asset_key: String,
    pub source_row_number: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefreshInsert {
    pub asset_key: String,
    pub instrument_id: Option<i64>,
    pub provisional_id: i64,
    pub row: MappedRow,
}

impl RefreshInsert {
    fn ledger(&self) -> LedgerTransaction {
        let proposed = &self.row.proposed;
        LedgerTransaction {
            id: self.provisional_id,
            trade_date: proposed.trade_date,
            kind: proposed.kind,
            quantity: stored_quantity(proposed),
            price: proposed.price,
            dividend_per_share: proposed.dividend_per_share,
            fx_rate_to_base: proposed.fx_rate_to_base,
            brokerage_base: proposed.brokerage_base.unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettlementFill {
    pub row: BatchRow,
    pub asset_key: String,
    pub source_row_number: usize,
    pub fx_rate_to_base: Decimal,
    pub source_value: Option<Decimal>,
    pub source_currency: Option<String>,
    pub brokerage: Option<Decimal>,
    pub brokerage_currency: Option<String>,
}

impl SettlementFill {
    fn from_match(old: &BatchRow, asset_key: &str, new: &MappedRow) -> Option<Self> {
        if old.0.ledger.fx_rate_to_base.is_some() {
            return None;
        }
        let brokerage = new
            .proposed
            .brokerage_base
            .filter(|_| old.0.brokerage.is_none());
        Some(Self {
            row: old.clone(),
            asset_key: asset_key.to_string(),
            source_row_number: new.source_row_number,
            fx_rate_to_base: new.proposed.fx_rate_to_base?,
            source_value: new.source_value.filter(|_| old.0.source_value.is_none()),
            source_currency: new
                .source_currency
                .clone()
                .filter(|_| old.0.source_currency.is_none()),
            brokerage,
            brokerage_currency: brokerage
                .filter(|_| old.0.brokerage_currency.is_none())
                .map(|_| "SEK".to_string()),
        })
    }

    fn ledger(&self) -> LedgerTransaction {
        let mut row = self.row.0.ledger.clone();
        row.fx_rate_to_base = Some(self.fx_rate_to_base);
        if let Some(brokerage) = self.brokerage {
            row.brokerage_base = brokerage;
        }
        row
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalReason {
    NotInExport,
    Redated {
        new_date: NaiveDate,
        new_source_row: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalLabel {
    PossiblyRedated,
    LikelyEarlierRedateTwin,
    DividendRestatedByAvanza,
    DividendShareCountFromFile,
}

impl RemovalLabel {
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::PossiblyRedated => "possibly re-dated",
            Self::LikelyEarlierRedateTwin => "likely left by an earlier re-date",
            Self::DividendRestatedByAvanza => "dividend re-stated by Avanza",
            Self::DividendShareCountFromFile => {
                "a replacement's share count was counted from this file only"
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DividendRestatement {
    pub source_row_number: usize,
    pub share_count: i64,
    pub count_from_file: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefreshRemoval {
    pub row: BatchRow,
    pub asset_key: String,
    pub reason: RemovalReason,
    pub labels: Vec<RemovalLabel>,
    /// Preview evidence only. The change token describes the writes.
    pub restated_by: Vec<DividendRestatement>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefreshAssetCounts {
    pub new: usize,
    pub already_imported: usize,
    pub will_remove: usize,
    pub redated: usize,
    pub filled: usize,
    pub kept_out_of_period: usize,
}

impl RefreshAssetCounts {
    pub fn has_proposed_change(&self) -> bool {
        self.new + self.will_remove + self.redated + self.filled > 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbsentKindCount {
    pub kind: TransactionKind,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefreshDiff {
    batch_id: i64,
    excluded: BTreeSet<String>,
    pub kept: Vec<KeptRow>,
    pub kept_counts: BTreeMap<KeepReason, usize>,
    pub kept_absent_kinds: Vec<AbsentKindCount>,
    pub fills: Vec<SettlementFill>,
    pub inserts: Vec<RefreshInsert>,
    pub matched_to_other: Vec<OtherMatch>,
    pub removals: Vec<RefreshRemoval>,
    pub predicted_ledgers: BTreeMap<String, Vec<LedgerTransaction>>,
    pub per_asset: BTreeMap<String, RefreshAssetCounts>,
}

impl RefreshDiff {
    pub fn excluded(&self) -> &BTreeSet<String> {
        &self.excluded
    }

    pub fn requires_removal_tick(&self) -> bool {
        self.removals
            .iter()
            .any(|removal| removal.reason == RemovalReason::NotInExport)
    }

    fn keep(&mut self, row: KeptRow) {
        *self.kept_counts.entry(row.reason).or_default() += 1;
        self.kept.push(row);
    }

    fn count_changes(&mut self) {
        for kept in &self.kept {
            let counts = self.per_asset.entry(kept.asset_key.clone()).or_default();
            match kept.reason {
                KeepReason::Matched => counts.already_imported += 1,
                KeepReason::OutOfPeriod => counts.kept_out_of_period += 1,
                _ => {}
            }
        }
        for matched in &self.matched_to_other {
            self.per_asset
                .entry(matched.asset_key.clone())
                .or_default()
                .already_imported += 1;
        }
        for insert in &self.inserts {
            self.per_asset
                .entry(insert.asset_key.clone())
                .or_default()
                .new += 1;
        }
        for fill in &self.fills {
            self.per_asset
                .entry(fill.asset_key.clone())
                .or_default()
                .filled += 1;
        }
        for removal in &self.removals {
            let counts = self.per_asset.entry(removal.asset_key.clone()).or_default();
            match removal.reason {
                RemovalReason::NotInExport => counts.will_remove += 1,
                RemovalReason::Redated { .. } => counts.redated += 1,
            }
        }
    }

    fn predict_ledgers(&mut self, inputs: &RefreshInputs, assets: &ResolvedAssets) {
        self.predicted_ledgers = self
            .per_asset
            .iter()
            .filter(|(_, counts)| counts.has_proposed_change())
            .map(|(key, _)| (key.clone(), Vec::new()))
            .collect();

        let filled: BTreeMap<_, _> = self
            .fills
            .iter()
            .map(|fill| (fill.row.0.ledger.id, fill))
            .collect();
        for kept in &self.kept {
            if let Some(ledger) = self.predicted_ledgers.get_mut(&kept.asset_key) {
                let old = &kept.row.0.ledger;
                ledger.push(
                    filled
                        .get(&old.id)
                        .map_or_else(|| old.clone(), |fill| fill.ledger()),
                );
            }
        }
        for other in &inputs.other_rows {
            if let Some(key) = assets.key_for(other.0.instrument_id) {
                if let Some(ledger) = self.predicted_ledgers.get_mut(key) {
                    ledger.push(other.0.ledger.clone());
                }
            }
        }
        for insert in &self.inserts {
            if let Some(ledger) = self.predicted_ledgers.get_mut(&insert.asset_key) {
                ledger.push(insert.ledger());
            }
        }
        for ledger in self.predicted_ledgers.values_mut() {
            ledger.sort_by_key(|row| (row.trade_date, row.id));
        }
    }
}

/// Existing rows are grouped under the key the export uses, including when
/// matching an instrument by exchange and symbol or a case-insensitive ISIN.
struct ResolvedAssets<'a> {
    mapped: BTreeMap<String, &'a ExistingInstrument>,
    keys: BTreeMap<i64, String>,
    deselected_ids: BTreeSet<i64>,
}

impl<'a> ResolvedAssets<'a> {
    fn new(
        prepared: &PreparedImport,
        ctx: &'a PlanContext,
        scope: &ExportScope,
        exclude: &BTreeSet<String>,
    ) -> Self {
        let mut mapped = BTreeMap::new();
        let mut keys = BTreeMap::new();
        let mut deselected_ids = BTreeSet::new();
        for outcome in &prepared.outcomes {
            let RowOutcome::Mapped(row) = outcome else {
                continue;
            };
            if let Some(existing) = ctx
                .existing_instruments
                .iter()
                .find(|i| i.matches(&row.instrument))
            {
                let key = row.instrument.asset_key();
                keys.entry(existing.id).or_insert_with(|| key.clone());
                if exclude.contains(&key) {
                    deselected_ids.insert(existing.id);
                }
                mapped.insert(key, existing);
            }
        }
        for existing in &ctx.existing_instruments {
            let stored_key = existing.asset_key();
            if exclude
                .iter()
                .any(|key| key.eq_ignore_ascii_case(&stored_key))
            {
                deselected_ids.insert(existing.id);
            }
            keys.entry(existing.id).or_insert_with(|| {
                scope
                    .mentioned
                    .iter()
                    .find(|key| key.eq_ignore_ascii_case(&stored_key))
                    .cloned()
                    .unwrap_or(stored_key)
            });
        }
        Self {
            mapped,
            keys,
            deselected_ids,
        }
    }

    fn key_for(&self, instrument_id: i64) -> Option<&str> {
        self.keys.get(&instrument_id).map(String::as_str)
    }
}

struct UnmatchedBatch<'a> {
    row: &'a BatchRow,
    asset_key: String,
    native_currency: Option<&'a str>,
    unreadable: bool,
}

enum ExistingMatch<'a> {
    Batch(UnmatchedBatch<'a>),
    Other(&'a OtherRow),
}

impl UnmatchedBatch<'_> {
    fn kept(&self, reason: KeepReason, matched_source_row: Option<usize>) -> KeptRow {
        KeptRow {
            row: self.row.clone(),
            asset_key: self.asset_key.clone(),
            reason,
            matched_source_row,
        }
    }
}

/// Compute the prospective refresh from the complete export and one selection.
/// A refusal produces no proposed writes.
pub fn build_refresh_diff(
    prepared: &PreparedImport,
    ctx: &PlanContext,
    inputs: &RefreshInputs,
    scope: &ExportScope,
    exclude: &BTreeSet<String>,
) -> Result<RefreshDiff, RefreshRefusal> {
    if let Some(refusal) = refresh_refusal(scope) {
        return Err(refusal);
    }
    let period = scope.period.ok_or(RefreshRefusal::NoDatedRows)?;
    let assets = ResolvedAssets::new(prepared, ctx, scope, exclude);
    let mut diff = RefreshDiff {
        batch_id: inputs.batch_id,
        excluded: exclude.clone(),
        kept: Vec::new(),
        kept_counts: BTreeMap::new(),
        kept_absent_kinds: Vec::new(),
        fills: Vec::new(),
        inserts: Vec::new(),
        matched_to_other: Vec::new(),
        removals: Vec::new(),
        predicted_ledgers: BTreeMap::new(),
        per_asset: BTreeMap::new(),
    };

    let native_currencies: BTreeMap<_, _> = ctx
        .existing_instruments
        .iter()
        .map(|instrument| (instrument.id, instrument.currency.as_str()))
        .collect();
    let mut batch_matches = BTreeMap::<_, VecDeque<_>>::new();
    let mut absent_kinds = BTreeMap::new();
    for row in &inputs.batch_rows {
        let id = row.0.instrument_id;
        let kind = row.0.ledger.kind;
        let asset_key = assets.key_for(id).unwrap_or_default();
        let deselected = assets.deselected_ids.contains(&id);
        let mentioned = scope.mentioned.contains(asset_key);
        let absent_kind = !scope.has_kind(kind);
        if absent_kind && !deselected && mentioned && period.contains(row.0.ledger.trade_date) {
            absent_kinds
                .entry(kind.as_db_str())
                .or_insert(AbsentKindCount { kind, count: 0 })
                .count += 1;
        }
        let old = UnmatchedBatch {
            row,
            asset_key: asset_key.to_string(),
            native_currency: native_currencies.get(&id).copied(),
            unreadable: is_unreadable(scope, asset_key, &row.0.ledger),
        };
        let reason = if deselected {
            Some(KeepReason::Deselected)
        } else if !mentioned {
            Some(KeepReason::Unmentioned)
        } else if absent_kind {
            Some(KeepReason::AbsentKind)
        } else {
            None
        };
        if let Some(reason) = reason {
            diff.keep(old.kept(reason, None));
        } else {
            batch_matches
                .entry(RowIdentity::from_ledger(id, &row.0.ledger))
                .or_default()
                .push_back(old);
        }
    }
    diff.kept_absent_kinds = absent_kinds.into_values().collect();

    let mut other_matches = BTreeMap::<_, VecDeque<_>>::new();
    for row in &inputs.other_rows {
        let identity = RowIdentity::from_ledger(row.0.instrument_id, &row.0.ledger);
        other_matches.entry(identity).or_default().push_back(row);
    }
    for (index, outcome) in prepared.outcomes.iter().enumerate() {
        let RowOutcome::Mapped(row) = outcome else {
            continue;
        };
        let export_key = row.instrument.asset_key();
        let instrument_id = assets.mapped.get(&export_key).map(|existing| existing.id);
        if exclude.contains(&export_key)
            || instrument_id.is_some_and(|id| assets.deselected_ids.contains(&id))
        {
            continue;
        }
        let asset_key = instrument_id
            .and_then(|id| assets.key_for(id))
            .unwrap_or(&export_key);
        let matched = instrument_id.and_then(|id| {
            let identity = RowIdentity::from_proposed(id, &row.proposed);
            batch_matches
                .get_mut(&identity)
                .and_then(VecDeque::pop_front)
                .map(ExistingMatch::Batch)
                .or_else(|| {
                    other_matches
                        .get_mut(&identity)
                        .and_then(VecDeque::pop_front)
                        .map(ExistingMatch::Other)
                })
        });
        match matched {
            Some(ExistingMatch::Batch(old)) => {
                if let Some(fill) = SettlementFill::from_match(old.row, asset_key, row) {
                    diff.fills.push(fill);
                }
                diff.keep(old.kept(KeepReason::Matched, Some(row.source_row_number)));
            }
            Some(ExistingMatch::Other(other)) => diff.matched_to_other.push(OtherMatch {
                row: other.clone(),
                asset_key: asset_key.to_string(),
                source_row_number: row.source_row_number,
            }),
            None => diff.inserts.push(RefreshInsert {
                asset_key: asset_key.to_string(),
                instrument_id,
                provisional_id: inputs.max_existing_id + 1 + index as i64,
                row: row.clone(),
            }),
        }
    }

    let mut unmatched: Vec<_> = batch_matches.into_values().flatten().collect();
    unmatched.sort_by_key(|old| old.row.0.ledger.id);
    classify_unmatched(&mut diff, &unmatched, period);
    diff.count_changes();
    diff.predict_ledgers(inputs, &assets);
    Ok(diff)
}

#[cfg(test)]
mod tests;
