use sqlx::SqlitePool;

use super::LedgerWrite;
use crate::{
    api::ApiError,
    db::transactions,
    domain::{self, LedgerTransaction},
};

pub(crate) const PROSPECTIVE_TRANSACTION_ID: i64 = i64::MAX;

pub async fn delete_transaction(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    let mut write = LedgerWrite::begin(pool, format!("delete transaction {id}")).await?;
    let existing = transactions::find_in_tx(write.conn(), id)
        .await?
        .ok_or_else(|| ApiError::not_found("transaction", id))?;
    let ledger =
        transactions::ledger_for_instrument_in_tx(write.conn(), existing.instrument_id).await?;
    assert_ledger_valid(ledger, Some(id), None)?;

    let deleted = transactions::delete_in_tx(write.conn(), id).await?;
    if deleted == 0 {
        return Err(ApiError::not_found("transaction", id));
    }

    write.commit().await
}

/// Re-derive the instrument's ledger with the proposed change applied.
pub(crate) fn assert_ledger_valid(
    mut ledger: Vec<LedgerTransaction>,
    exclude_id: Option<i64>,
    extra: Option<LedgerTransaction>,
) -> Result<(), ApiError> {
    if let Some(excluded) = exclude_id {
        ledger.retain(|tx| tx.id != excluded);
    }
    if let Some(extra) = extra {
        ledger.push(extra);
    }
    ledger.sort_by_key(|tx| (tx.trade_date, tx.id));
    domain::derive_position(&ledger).map_err(|error| {
        let transaction_id = (error.transaction_id() != PROSPECTIVE_TRANSACTION_ID)
            .then_some(error.transaction_id());
        ApiError::from_ledger_error(error, transaction_id)
    })?;
    Ok(())
}
