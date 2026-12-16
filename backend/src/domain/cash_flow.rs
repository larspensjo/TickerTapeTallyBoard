use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::performance::PeriodLedger;
use super::transaction::{LedgerTransaction, TransactionKind};
use super::valuation::{Availability, ValuationReason};

/// A cash flow event within a period: positive means money into the instrument (buy cost),
/// negative means money out (sell proceeds).
#[derive(Debug, Clone)]
pub struct CashFlow {
    pub date: NaiveDate,
    /// Positive = money into the instrument (buy cost). Negative = money out (sell proceeds).
    pub amount_base: Decimal,
}

/// Collect base-currency cash flows at executed amounts.
///
/// Buys are positive, while net sell proceeds and dividends are negative.
/// Returns `Unavailable` if a transaction is missing a price or a required FX rate.
pub fn period_cash_flows(
    period: &PeriodLedger,
    is_sek_instrument: bool,
) -> Availability<Vec<CashFlow>> {
    let mut flows = Vec::new();
    for tx in &period.period_transactions {
        match tx.kind {
            TransactionKind::Buy => {
                let p = match tx.price {
                    Some(p) => p,
                    None => {
                        return Availability::Unavailable {
                            reasons: vec![ValuationReason::MissingTransactionPrice {
                                transaction_id: tx.id,
                            }],
                        }
                    }
                };
                let f = if is_sek_instrument {
                    Decimal::ONE
                } else {
                    match tx.fx_rate_to_base {
                        Some(f) => f,
                        None => {
                            return Availability::Unavailable {
                                reasons: vec![ValuationReason::MissingTransactionFx {
                                    transaction_id: tx.id,
                                }],
                            }
                        }
                    }
                };
                let qty = Decimal::from(tx.quantity);
                flows.push(CashFlow {
                    date: tx.trade_date,
                    amount_base: qty * p * f + tx.brokerage_base,
                });
            }
            TransactionKind::Sell => {
                let p = match tx.price {
                    Some(p) => p,
                    None => {
                        return Availability::Unavailable {
                            reasons: vec![ValuationReason::MissingTransactionPrice {
                                transaction_id: tx.id,
                            }],
                        }
                    }
                };
                let f = if is_sek_instrument {
                    Decimal::ONE
                } else {
                    match tx.fx_rate_to_base {
                        Some(f) => f,
                        None => {
                            return Availability::Unavailable {
                                reasons: vec![ValuationReason::MissingTransactionFx {
                                    transaction_id: tx.id,
                                }],
                            }
                        }
                    }
                };
                let qty = Decimal::from(-tx.quantity);
                let proceeds = qty * p * f - tx.brokerage_base;
                flows.push(CashFlow {
                    date: tx.trade_date,
                    amount_base: -proceeds,
                });
            }
            TransactionKind::Dividend => {
                let income = match executed_dividend_base(tx, is_sek_instrument) {
                    Ok(income) => income,
                    Err(reason) => return Availability::unavailable(reason),
                };
                flows.push(CashFlow {
                    date: tx.trade_date,
                    amount_base: -income,
                });
            }
            TransactionKind::Split => {}
        }
    }
    Availability::Available(flows)
}

pub(super) fn executed_dividend_base(
    tx: &LedgerTransaction,
    is_sek_instrument: bool,
) -> Result<Decimal, ValuationReason> {
    let dividend_per_share =
        tx.dividend_per_share
            .ok_or(ValuationReason::MissingTransactionPrice {
                transaction_id: tx.id,
            })?;
    let fx = if is_sek_instrument {
        Decimal::ONE
    } else {
        tx.fx_rate_to_base
            .ok_or(ValuationReason::MissingTransactionFx {
                transaction_id: tx.id,
            })?
    };
    Ok(Decimal::from(tx.quantity) * dividend_per_share * fx)
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub(crate) fn date(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    pub(crate) fn split_tx(id: i64, d: &str, delta: i64) -> LedgerTransaction {
        LedgerTransaction {
            id,
            trade_date: date(d),
            kind: TransactionKind::Split,
            quantity: delta,
            price: None,
            dividend_per_share: None,
            fx_rate_to_base: None,
            brokerage_base: Decimal::ZERO,
        }
    }

    pub(crate) fn buy_with_fx(
        id: i64,
        d: &str,
        qty: i64,
        price: Decimal,
        fx: Decimal,
        brokerage: Decimal,
    ) -> LedgerTransaction {
        LedgerTransaction {
            id,
            trade_date: date(d),
            kind: TransactionKind::Buy,
            quantity: qty,
            price: Some(price),
            dividend_per_share: None,
            fx_rate_to_base: Some(fx),
            brokerage_base: brokerage,
        }
    }

    pub(crate) fn dividend_tx(
        id: i64,
        d: &str,
        qty: i64,
        price: Decimal,
        fx: Option<Decimal>,
    ) -> LedgerTransaction {
        LedgerTransaction {
            id,
            trade_date: date(d),
            kind: TransactionKind::Dividend,
            quantity: qty,
            price: None,
            dividend_per_share: Some(price),
            fx_rate_to_base: fx,
            brokerage_base: Decimal::ZERO,
        }
    }

    pub(crate) fn avail(a: &Availability<Decimal>) -> Decimal {
        match a {
            Availability::Available(v) => *v,
            Availability::Unavailable { reasons } => {
                panic!("expected Available, got {:?}", reasons)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::performance::reconstruct_period;
    use super::super::period_amounts::period_income;
    use super::test_support::{buy_with_fx, date, dividend_tx, split_tx};
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn dietz_flows_use_executed_amounts() {
        let transactions = [
            buy_with_fx(1, "2026-06-01", 100, dec!(10), dec!(10), Decimal::ZERO),
            split_tx(2, "2026-08-01", 100),
        ];
        let period =
            reconstruct_period(&transactions, date("2026-06-01"), date("2026-06-30")).unwrap();
        let Availability::Available(flows) = period_cash_flows(&period, false) else {
            panic!("expected available flows");
        };

        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].amount_base, dec!(10000));
    }

    #[test]
    fn period_cash_flows_include_dividend_as_negative_flow() {
        // Dividend = cash out of investment -> negative amount_base
        let txs = vec![
            buy_with_fx(1, "2026-06-05", 100, dec!(10), dec!(10), Decimal::ZERO),
            dividend_tx(2, "2026-06-15", 100, dec!(0.25), Some(dec!(10))),
        ];
        let p = reconstruct_period(&txs, date("2026-06-01"), date("2026-06-30")).unwrap();
        let flows = match period_cash_flows(&p, false) {
            Availability::Available(v) => v,
            _ => panic!("expected available"),
        };
        // buy: +10_000; dividend: -250
        assert_eq!(flows.len(), 2);
        let buy_flow = flows
            .iter()
            .find(|f| f.amount_base > Decimal::ZERO)
            .expect("buy flow");
        let div_flow = flows
            .iter()
            .find(|f| f.amount_base < Decimal::ZERO)
            .expect("dividend flow");
        assert_eq!(buy_flow.amount_base, dec!(10000));
        assert_eq!(div_flow.amount_base, dec!(-250));
    }

    #[test]
    fn dividend_income_and_cash_flows_report_the_same_missing_input() {
        let buy = buy_with_fx(1, "2026-06-05", 100, dec!(10), dec!(10), Decimal::ZERO);
        let dividend = dividend_tx(2, "2026-06-15", 100, dec!(0.25), None);
        for (dividend_per_share, reason) in [
            (
                None,
                ValuationReason::MissingTransactionPrice { transaction_id: 2 },
            ),
            (
                Some(dec!(0.25)),
                ValuationReason::MissingTransactionFx { transaction_id: 2 },
            ),
        ] {
            let transactions = [
                buy.clone(),
                LedgerTransaction {
                    dividend_per_share,
                    ..dividend.clone()
                },
            ];
            let period =
                reconstruct_period(&transactions, date("2026-06-01"), date("2026-06-30")).unwrap();
            let expected = vec![reason];

            assert_eq!(period_income(&period, false).reasons(), expected);
            assert_eq!(period_cash_flows(&period, false).reasons(), expected);
        }
    }
}
