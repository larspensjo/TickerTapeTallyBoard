use std::collections::BTreeMap;

use chrono::NaiveDate;

use crate::domain::{LedgerTransaction, TransactionKind};

use super::{
    CoveredPeriod, DividendRestatement, ExportScope, KeepReason, RefreshDiff, RefreshInsert,
    RefreshRemoval, RemovalLabel, RemovalReason, StoredRow, UnmatchedBatch,
};
use crate::import::core::outcome::ShareCountOrigin;
use crate::import::core::row_identity::stored_quantity;

const REDATE_DAYS: u64 = 7;

fn within_week(a: NaiveDate, b: NaiveDate) -> bool {
    (a - b).num_days().unsigned_abs() <= REDATE_DAYS
}

fn is_trade(kind: TransactionKind) -> bool {
    matches!(kind, TransactionKind::Buy | TransactionKind::Sell)
}

pub(super) fn is_unreadable(scope: &ExportScope, asset_key: &str, row: &LedgerTransaction) -> bool {
    scope.unreadable.iter().any(|marker| {
        marker.asset_key.eq_ignore_ascii_case(asset_key)
            && marker.kind == row.kind
            && within_week(marker.trade_date, row.trade_date)
    })
}

fn is_redate_candidate(
    old: &UnmatchedBatch<'_>,
    new: &RefreshInsert,
    period: CoveredPeriod,
) -> bool {
    let stored = &old.row.0;
    let ledger = &stored.ledger;
    let proposed = &new.row.proposed;
    if Some(stored.instrument_id) != new.instrument_id
        || ledger.kind != proposed.kind
        || !is_trade(ledger.kind)
        || ledger.quantity != stored_quantity(proposed)
        || !within_week(ledger.trade_date, proposed.trade_date)
        || !period.contains(proposed.trade_date)
    {
        return false;
    }

    let strict = ledger.price.is_some()
        && ledger.price == proposed.price
        && stored.source_value.is_some()
        && stored.source_value == new.row.source_value;
    let unsettled = ledger.fx_rate_to_base.is_none()
        && stored
            .source_currency
            .as_deref()
            .zip(old.native_currency)
            .is_some_and(|(source, native)| {
                !native.is_empty() && source.eq_ignore_ascii_case(native)
            });
    strict || (period.contains(ledger.trade_date) && unsettled)
}

fn is_earlier_twin(old: &StoredRow, matched: &StoredRow) -> bool {
    let left = &old.ledger;
    let right = &matched.ledger;
    old.instrument_id == matched.instrument_id
        && is_trade(left.kind)
        && left.kind == right.kind
        && left.quantity == right.quantity
        && left.price == right.price
        && old.source_value.is_some()
        && old.source_value == matched.source_value
        && left.trade_date != right.trade_date
        && within_week(left.trade_date, right.trade_date)
}

fn is_restated_dividend(old: &StoredRow, new: &RefreshInsert) -> bool {
    old.ledger.kind == TransactionKind::Dividend
        && new.row.proposed.kind == TransactionKind::Dividend
        && Some(old.instrument_id) == new.instrument_id
        && old.source_value.is_some()
        && old.source_value == new.row.source_value
        && old.source_currency.is_some()
        && old.source_currency == new.row.source_currency
        && within_week(old.ledger.trade_date, new.row.proposed.trade_date)
}

pub(super) fn classify_unmatched(
    diff: &mut RefreshDiff,
    unmatched: &[UnmatchedBatch<'_>],
    period: CoveredPeriod,
) {
    let mut matched_by_instrument = BTreeMap::<_, Vec<_>>::new();
    for kept in &diff.kept {
        if kept.reason == KeepReason::Matched {
            let row = &kept.row.0;
            matched_by_instrument
                .entry(row.instrument_id)
                .or_default()
                .push(row);
        }
    }
    let mut inserts_by_instrument = BTreeMap::<_, Vec<_>>::new();
    for (index, insert) in diff.inserts.iter().enumerate() {
        if let Some(id) = insert.instrument_id {
            inserts_by_instrument.entry(id).or_default().push(index);
        }
    }

    // Build the whole candidate graph before accepting a pair. This avoids
    // making an ambiguous match unique by consuming its alternatives first.
    // Twins contribute to ambiguity even though they cannot be paired.
    let mut incoming = vec![0; diff.inserts.len()];
    let candidate_graph: Vec<_> = unmatched
        .iter()
        .map(|old| {
            let id = old.row.0.instrument_id;
            let twin = matched_by_instrument
                .get(&id)
                .is_some_and(|matched| matched.iter().any(|row| is_earlier_twin(&old.row.0, row)));
            let mut candidates = Vec::new();
            if !old.unreadable {
                for &index in inserts_by_instrument.get(&id).into_iter().flatten() {
                    if is_redate_candidate(old, &diff.inserts[index], period) {
                        candidates.push(index);
                        incoming[index] += 1;
                    }
                }
            }
            (twin, candidates)
        })
        .collect();

    for (old, (twin, candidates)) in unmatched.iter().zip(&candidate_graph) {
        let row = &old.row.0;
        let pair = candidates
            .first()
            .filter(|&&index| !*twin && candidates.len() == 1 && incoming[index] == 1);
        if let Some(&index) = pair {
            let new = &diff.inserts[index].row;
            diff.removals.push(RefreshRemoval {
                row: old.row.clone(),
                asset_key: old.asset_key.clone(),
                reason: RemovalReason::Redated {
                    new_date: new.proposed.trade_date,
                    new_source_row: new.source_row_number,
                },
                labels: Vec::new(),
                restated_by: Vec::new(),
            });
        } else if old.unreadable {
            diff.keep(old.kept(KeepReason::Unreadable, None));
        } else if !period.contains(row.ledger.trade_date) {
            diff.keep(old.kept(KeepReason::OutOfPeriod, None));
        } else {
            let mut labels = Vec::new();
            if *twin {
                labels.push(RemovalLabel::LikelyEarlierRedateTwin);
            } else if !candidates.is_empty() {
                labels.push(RemovalLabel::PossiblyRedated);
            }
            let restated_by: Vec<_> = inserts_by_instrument
                .get(&row.instrument_id)
                .into_iter()
                .flatten()
                .map(|&index| &diff.inserts[index])
                .filter(|new| is_restated_dividend(row, new))
                .map(|new| DividendRestatement {
                    source_row_number: new.row.source_row_number,
                    share_count: new.row.proposed.quantity,
                    count_from_file: new.row.dividend_inputs.is_some_and(|inputs| {
                        inputs.share_count == ShareCountOrigin::ComputedFromFile
                    }),
                })
                .collect();
            if !restated_by.is_empty() {
                labels.push(RemovalLabel::DividendRestatedByAvanza);
            }
            if restated_by.iter().any(|candidate| {
                candidate.count_from_file && candidate.share_count != row.ledger.quantity
            }) {
                labels.push(RemovalLabel::DividendShareCountFromFile);
            }
            diff.removals.push(RefreshRemoval {
                row: old.row.clone(),
                asset_key: old.asset_key.clone(),
                reason: RemovalReason::NotInExport,
                labels,
                restated_by,
            });
        }
    }
}
