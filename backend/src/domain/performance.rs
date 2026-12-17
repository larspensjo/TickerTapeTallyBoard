use chrono::NaiveDate;
use rust_decimal::Decimal;

pub use super::holding_period_return::{
    apply_annualisation, compute_modified_dietz, compute_modified_dietz_denominator,
    DisplayPercentKind,
};
pub use super::period_amounts::{compute_period_amounts, PeriodAmounts};
use super::position::{derive_position, Position};
use super::price_scale::{split_steps, SplitStep, ValuationPrice};
use super::transaction::{LedgerError, LedgerTransaction};

pub struct PeriodLedger {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    pub start_position: Position,
    pub period_transactions: Vec<LedgerTransaction>,
    pub end_position: Position,
    pub(crate) split_steps: Vec<SplitStep>,
}

impl PeriodLedger {
    pub(super) fn opening_price_scale(&self, price: &ValuationPrice) -> Option<Decimal> {
        let opening_date = self.start_date.pred_opt()?;
        price.scale(&self.split_steps, opening_date)
    }

    pub(super) fn end_price_scale(&self, price: &ValuationPrice) -> Option<Decimal> {
        price.scale(&self.split_steps, self.end_date)
    }
}

/// `all_transactions` must be the instrument's full ledger in ledger order
/// (by trade date, then id): the split scales depend on that order.
pub fn reconstruct_period(
    all_transactions: &[LedgerTransaction],
    start_date: NaiveDate,
    end_date: NaiveDate,
) -> Result<PeriodLedger, LedgerError> {
    debug_assert!(
        all_transactions.is_sorted_by_key(|tx| tx.trade_date),
        "reconstruct_period expects a date-ordered ledger"
    );
    let pre: Vec<_> = all_transactions
        .iter()
        .filter(|t| t.trade_date < start_date)
        .cloned()
        .collect();
    let period: Vec<_> = all_transactions
        .iter()
        .filter(|t| t.trade_date >= start_date && t.trade_date <= end_date)
        .cloned()
        .collect();
    let through_end: Vec<_> = all_transactions
        .iter()
        .filter(|t| t.trade_date <= end_date)
        .cloned()
        .collect();
    let start_position = derive_position(&pre)?;
    let end_position = derive_position(&through_end)?;
    let split_steps = split_steps(all_transactions, 0).collect();

    Ok(PeriodLedger {
        start_date,
        end_date,
        start_position,
        period_transactions: period,
        end_position,
        split_steps,
    })
}

/// Computes the cumulative split factor for a slice of transactions,
/// given the quantity already held before the first transaction in the slice.
/// For each Split with delta d when running quantity is q: factor *= (q + d) / q.
pub(crate) fn split_factor(
    transactions: &[LedgerTransaction],
    opening_qty: i64,
) -> Result<Decimal, LedgerError> {
    Ok(split_steps(transactions, opening_qty).fold(Decimal::ONE, |scale, step| scale * step.ratio))
}

#[cfg(test)]
mod tests {
    use super::super::cash_flow::test_support::{date, split_tx};
    use super::super::transaction::TransactionKind;
    use super::*;
    use rust_decimal_macros::dec;

    fn adjusted_close(day: &str) -> ValuationPrice {
        ValuationPrice {
            candidate: crate::domain::PriceCandidate {
                date: date(day),
                close: Decimal::ONE,
                currency: "SEK".into(),
                source: crate::domain::ProviderCode::new("PRIMARY"),
            },
            fetched_on: Some(date("2026-08-03")),
            restates_history: true,
        }
    }

    fn buy(id: i64, d: &str, qty: i64) -> LedgerTransaction {
        LedgerTransaction {
            id,
            trade_date: date(d),
            kind: TransactionKind::Buy,
            quantity: qty,
            price: Some(dec!(10)),
            dividend_per_share: None,
            fx_rate_to_base: Some(dec!(10)),
            brokerage_base: Decimal::ZERO,
        }
    }

    #[test]
    fn buy_before_start_is_in_start_position() {
        let txs = vec![buy(1, "2026-01-01", 100)];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        assert_eq!(p.start_position.quantity, 100);
        assert_eq!(p.period_transactions.len(), 0);
        assert_eq!(p.end_position.quantity, 100);
    }

    #[test]
    fn buy_on_start_date_is_period_flow_not_start_position() {
        let txs = vec![buy(1, "2026-06-01", 100)];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        assert_eq!(p.start_position.quantity, 0);
        assert_eq!(p.period_transactions.len(), 1);
        assert_eq!(p.end_position.quantity, 100);
    }

    #[test]
    fn buy_after_end_excluded_from_end_position() {
        let txs = vec![buy(1, "2026-07-01", 100)];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        assert_eq!(p.start_position.quantity, 0);
        assert_eq!(p.period_transactions.len(), 0);
        assert_eq!(p.end_position.quantity, 0);
    }

    #[test]
    fn in_period_split_scales_the_opening_only() {
        // 100 shares held before start, 2:1 split mid-period:
        // factor = (100 + 100) / 100 = 2
        let txs = vec![buy(1, "2026-01-01", 100), split_tx(2, "2026-06-15", 100)];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        assert_eq!(p.start_position.quantity, 100);
        assert_eq!(p.end_position.quantity, 200);
        assert_eq!(
            p.opening_price_scale(&adjusted_close("2026-05-29"))
                .unwrap(),
            dec!(2)
        );
        assert_eq!(
            p.end_price_scale(&adjusted_close("2026-06-30")).unwrap(),
            dec!(1)
        );
    }

    #[test]
    fn post_period_split_scales_both_opening_and_end() {
        // 100 shares held, 2:1 split after end_date:
        // post factor = (100 + 100) / 100 = 2
        let txs = vec![buy(1, "2026-01-01", 100), split_tx(2, "2026-08-01", 100)];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        assert_eq!(p.end_position.quantity, 100);
        assert_eq!(
            p.opening_price_scale(&adjusted_close("2026-05-29"))
                .unwrap(),
            dec!(2)
        );
        assert_eq!(
            p.end_price_scale(&adjusted_close("2026-06-30")).unwrap(),
            dec!(2)
        );
    }

    #[test]
    fn split_before_the_period_leaves_the_opening_unscaled() {
        // The opening position already holds the post-split 200 shares.
        let txs = vec![buy(1, "2026-01-01", 100), split_tx(2, "2026-03-01", 100)];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        assert_eq!(p.start_position.quantity, 200);
        assert_eq!(
            p.opening_price_scale(&adjusted_close("2026-05-29"))
                .unwrap(),
            dec!(1)
        );
        assert_eq!(
            p.end_price_scale(&adjusted_close("2026-06-30")).unwrap(),
            dec!(1)
        );
    }

    #[test]
    fn split_on_the_last_day_is_already_in_the_end_quantity() {
        let txs = vec![buy(1, "2026-01-01", 100), split_tx(2, "2026-06-30", 100)];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        assert_eq!(p.end_position.quantity, 200);
        assert_eq!(
            p.end_price_scale(&adjusted_close("2026-06-30")).unwrap(),
            dec!(1)
        );
        assert_eq!(
            p.opening_price_scale(&adjusted_close("2026-05-29"))
                .unwrap(),
            dec!(2)
        );
    }

    #[test]
    fn split_after_an_in_period_buy_uses_the_running_quantity() {
        let txs = vec![buy(1, "2026-06-05", 100), split_tx(2, "2026-06-15", 100)];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        assert_eq!(
            p.opening_price_scale(&adjusted_close("2026-05-29"))
                .unwrap(),
            dec!(2)
        );
    }
}
