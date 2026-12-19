use std::collections::{BTreeMap, BTreeSet};

use crate::domain::{LedgerTransaction, TransactionKind};

use super::outcome::{MappedRow, RowNote, RowOutcome};

const SPLIT_AFTER_SAME_DAY_ROW: &str = "split_after_same_day_row";

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Placement {
    SourceRow(usize),
    BeforeSameDayRow,
    Unchanged,
}

/// Move mapped splits ahead of the first other mapped row for their security
/// and date. Leave all other outcomes in their existing relative order.
pub(in crate::import) fn splits_first(outcomes: Vec<RowOutcome>) -> Vec<RowOutcome> {
    let mut first_rows = BTreeMap::new();
    let mut source_anchors = Vec::new();
    for (index, outcome) in outcomes.iter().enumerate() {
        let source_row = match outcome {
            RowOutcome::Mapped(row) if row.proposed.kind == TransactionKind::Split => continue,
            RowOutcome::Mapped(row) => {
                first_rows
                    .entry((row.instrument.asset_key(), row.proposed.trade_date))
                    .or_insert(index);
                Some(row.source_row_number)
            }
            RowOutcome::Skip { note, .. }
            | RowOutcome::Excluded { note, .. }
            | RowOutcome::Error { note, .. } => note.row,
        };
        if let Some(row) = source_row {
            // A netted outcome can be out of source order. Keep the first
            // outcome that reaches each new source row so it is still an anchor.
            if source_anchors.last().is_none_or(|&(last, _)| row > last) {
                source_anchors.push((row, index));
            }
        }
    }

    let end = outcomes.len();
    let mut indexed: Vec<_> = outcomes.into_iter().enumerate().collect();
    indexed.sort_by_cached_key(|(index, outcome)| {
        if let RowOutcome::Mapped(split) = outcome {
            if split.proposed.kind == TransactionKind::Split {
                let day = (split.instrument.asset_key(), split.proposed.trade_date);
                if let Some(&first_row) = first_rows.get(&day) {
                    // The stable sort preserves the original order of splits on this day.
                    return (first_row, Placement::BeforeSameDayRow);
                }
                let next =
                    source_anchors.partition_point(|&(row, _)| row <= split.source_row_number);
                let anchor = source_anchors.get(next).map_or(end, |&(_, index)| index);
                return (anchor, Placement::SourceRow(split.source_row_number));
            }
        }
        (*index, Placement::Unchanged)
    });
    indexed.into_iter().map(|(_, outcome)| outcome).collect()
}

/// Check one predicted security ledger in (trade_date, id) order. Report each
/// blocking stored trade against the first new split on its day.
pub(super) fn stored_trade_errors<'a>(
    ledger: &[LedgerTransaction],
    max_existing_id: i64,
    listed_trade_ids: &BTreeSet<i64>,
    mapped_row: impl Fn(i64) -> Option<&'a MappedRow>,
) -> Vec<RowNote> {
    let mut errors = Vec::new();
    for day in ledger.chunk_by(|left, right| left.trade_date == right.trade_date) {
        let Some(split_index) = day
            .iter()
            .position(|row| row.kind == TransactionKind::Split && row.id > max_existing_id)
        else {
            continue;
        };
        let Some(split) = mapped_row(day[split_index].id) else {
            continue;
        };
        for trade in &day[..split_index] {
            if trade.id <= max_existing_id
                && matches!(trade.kind, TransactionKind::Buy | TransactionKind::Sell)
            {
                errors.push(stored_trade_error(
                    split,
                    trade,
                    listed_trade_ids.contains(&trade.id),
                ));
            }
        }
    }
    errors
}

fn stored_trade_error(split: &MappedRow, trade: &LedgerTransaction, listed: bool) -> RowNote {
    let kind = trade.kind.as_db_str().to_ascii_lowercase();
    let name = split.instrument.name.trim();
    let name = if name.is_empty() {
        &split.instrument.symbol
    } else {
        name
    };
    let date = trade.trade_date;
    let quantity = trade.quantity.unsigned_abs();
    let recovery = if listed {
        "This export lists the trade. Check that the preview shows it as already imported and \
         note any edits you made, such as the note, exchange rate or brokerage. Then delete the \
         trade in Transactions. You can delete a buy only if you would still have enough shares \
         for the later sales. Import again to add the trade after the split, then reapply your edits."
    } else {
        "The trade is not in this export. Note its details, including any edits, before deleting \
         it in Transactions. Re-enter it by hand after the import."
    };
    RowNote {
        row: Some(split.source_row_number),
        code: SPLIT_AFTER_SAME_DAY_ROW,
        message: format!(
            "The import cannot add the split for {name} on {date} because it would come after the existing {kind} of {quantity} shares. {recovery}"
        ),
    }
}

#[cfg(test)]
mod tests;
