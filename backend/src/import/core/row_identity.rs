use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::domain::{LedgerTransaction, ProposedTransaction, TransactionKind};

/// Shared identity for exact import matches. Ancillary settlement and audit
/// fields do not affect it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowIdentity {
    instrument_id: i64,
    kind: &'static str,
    trade_date: NaiveDate,
    quantity: i64,
    price: Option<Decimal>,
    dividend_per_share: Option<Decimal>,
}

impl RowIdentity {
    pub fn from_ledger(instrument_id: i64, row: &LedgerTransaction) -> Self {
        Self {
            instrument_id,
            kind: row.kind.as_db_str(),
            trade_date: row.trade_date,
            quantity: row.quantity,
            price: row.price,
            dividend_per_share: row.dividend_per_share,
        }
    }

    pub fn from_proposed(instrument_id: i64, row: &ProposedTransaction) -> Self {
        Self {
            instrument_id,
            kind: row.kind.as_db_str(),
            trade_date: row.trade_date,
            quantity: stored_quantity(row),
            price: row.price,
            dividend_per_share: row.dividend_per_share,
        }
    }
}

/// The stored dividend quantity is the eligible share count.
pub(super) fn stored_quantity(row: &ProposedTransaction) -> i64 {
    match row.kind {
        TransactionKind::Sell => -row.quantity,
        _ => row.quantity,
    }
}
