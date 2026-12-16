use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::transaction::{LedgerTransaction, TransactionKind};

#[derive(Clone, Copy)]
pub(super) struct SplitStep {
    pub(super) date: NaiveDate,
    ratio: Decimal,
}

/// Compute split ratios from transactions in ledger order, starting with the
/// quantity held before the first transaction. A split while flat has no ratio.
pub(super) fn split_steps(
    transactions: &[LedgerTransaction],
    mut quantity: i64,
) -> impl Iterator<Item = SplitStep> + '_ {
    transactions.iter().filter_map(move |tx| match tx.kind {
        TransactionKind::Buy | TransactionKind::Sell => {
            quantity += tx.quantity;
            None
        }
        TransactionKind::Split if quantity > 0 => {
            let after = quantity + tx.quantity;
            let ratio = Decimal::from(after) / Decimal::from(quantity);
            quantity = after;
            Some(SplitStep {
                date: tx.trade_date,
                ratio,
            })
        }
        TransactionKind::Split | TransactionKind::Dividend => None,
    })
}

/// Use the splits that the ledger position has yet to reflect when closes are
/// already on the latest split scale.
pub(super) fn latest_price_scale(steps: impl Iterator<Item = SplitStep>) -> Decimal {
    steps.fold(Decimal::ONE, |scale, step| scale * step.ratio)
}

/// Express a ledger quantity on the scale of the close used to value it.
pub(super) fn valuation_quantity(ledger_quantity: i64, close_scale: Decimal) -> Decimal {
    Decimal::from(ledger_quantity) * close_scale
}
