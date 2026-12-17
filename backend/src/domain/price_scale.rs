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

/// Scale from ledger shares to the shares represented by this close.
/// A missing UTC fetch date means unreadable provenance. A missing result
/// means the scale cannot be determined for this valuation.
pub(super) fn close_price_scale(
    _close_date: NaiveDate,
    _fetched_on: Option<NaiveDate>,
    _restates_history: bool,
    _steps: &[SplitStep],
    _ledger_date: NaiveDate,
) -> Option<Decimal> {
    unimplemented!("value a close on its split scale at the effective ledger date")
}

/// Express a ledger quantity on the scale of the close used to value it.
pub(super) fn valuation_quantity(ledger_quantity: i64, close_scale: Decimal) -> Decimal {
    Decimal::from(ledger_quantity) * close_scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::cash_flow::test_support::{buy_with_fx, split_tx};
    use rust_decimal_macros::dec;

    fn june(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 6, day).expect("fixture date")
    }

    fn two_for_one() -> [SplitStep; 1] {
        [SplitStep {
            date: june(15),
            ratio: dec!(2),
        }]
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn close_dated_on_or_after_a_split_reflects_it() {
        for day in [15, 16] {
            assert_eq!(
                close_price_scale(june(day), Some(june(17)), false, &two_for_one(), june(17)),
                Some(dec!(1))
            );
        }
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn close_fetched_on_or_before_a_split_is_pre_split() {
        for day in [15, 12] {
            assert_eq!(
                close_price_scale(june(12), Some(june(day)), true, &two_for_one(), june(12)),
                Some(dec!(1))
            );
        }
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn restating_source_fetched_after_a_split_reflects_it() {
        assert_eq!(
            close_price_scale(june(12), Some(june(16)), true, &two_for_one(), june(12)),
            Some(dec!(2))
        );
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn non_restating_source_fetched_after_a_split_is_unknown() {
        assert_eq!(
            close_price_scale(june(12), Some(june(16)), false, &two_for_one(), june(12)),
            None
        );
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn unreadable_fetch_time_is_unknown_only_when_a_split_follows() {
        let steps = two_for_one();
        assert_eq!(
            close_price_scale(june(12), None, true, &steps, june(16)),
            None
        );
        assert_eq!(
            close_price_scale(june(15), None, true, &steps, june(16)),
            Some(dec!(1))
        );
        assert_eq!(
            close_price_scale(june(12), None, true, &[], june(16)),
            Some(dec!(1))
        );
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn carry_forward_across_a_split_divides_by_its_ratio() {
        for day in [15, 16] {
            assert_eq!(
                close_price_scale(june(12), Some(june(12)), true, &two_for_one(), june(day)),
                Some(dec!(0.5))
            );
        }
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn two_successive_splits_with_different_fetch_dates() {
        // 5 → 15 → 30. Both closes already reflect the first split.
        let ledger = [split_tx(1, "2026-06-08", 10), split_tx(2, "2026-06-15", 15)];
        let steps: Vec<_> = split_steps(&ledger, 5).collect();
        assert_eq!(
            close_price_scale(june(4), Some(june(12)), true, &steps, june(16)),
            Some(dec!(0.5))
        );
        assert_eq!(
            close_price_scale(june(5), Some(june(16)), true, &steps, june(12)),
            Some(dec!(2))
        );
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn split_on_the_first_reporting_day() {
        let opening = june(15).pred_opt().unwrap();
        for (fetched, scale) in [(12, dec!(1)), (16, dec!(2))] {
            assert_eq!(
                close_price_scale(june(12), Some(june(fetched)), true, &two_for_one(), opening),
                Some(scale)
            );
        }
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn reverse_split_and_odd_ratio_give_exact_decimals() {
        // The ratio comes from a later holding of ten, while only five
        // shares were held on the valuation date.
        for (delta, expected) in [(-5, dec!(2.5)), (5, dec!(7.5))] {
            let ledger = [
                buy_with_fx(1, "2026-06-12", 5, dec!(10), dec!(1), dec!(0)),
                split_tx(2, "2026-06-15", delta),
            ];
            let steps: Vec<_> = split_steps(&ledger, 5).collect();
            let scale = close_price_scale(june(10), Some(june(16)), true, &steps, june(10));
            assert_eq!(valuation_quantity(5, scale.expect("known ratio")), expected);
        }
    }

    #[test]
    #[ignore = "fixed by the date-aware price scale"]
    fn split_while_nothing_was_held_has_no_ratio() {
        let ledger = [split_tx(1, "2026-06-15", 7)];
        let steps: Vec<_> = split_steps(&ledger, 0).collect();
        assert_eq!(
            close_price_scale(june(12), Some(june(16)), true, &steps, june(12)),
            Some(dec!(1))
        );
        assert!(steps.is_empty());
    }
}
