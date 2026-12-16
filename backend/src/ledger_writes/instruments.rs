use serde_json::json;
use sqlx::SqlitePool;

use super::LedgerWrite;
use crate::{
    api::ApiError,
    db::{fundamental_values, instruments, prices, provider_symbols, transactions},
    domain::derive_position,
};

pub(crate) async fn delete_unused_instrument(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    let mut write = LedgerWrite::begin(pool, format!("delete instrument {id}")).await?;
    let conn = write.conn();
    let instrument = instruments::find_in_tx(conn, id)
        .await?
        .ok_or_else(|| ApiError::not_found("instrument", id))?;
    let ledger = transactions::ledger_for_instrument_in_tx(conn, id).await?;
    let position = derive_position(&ledger).map_err(|error| {
        ApiError::internal(format!(
            "instrument delete: inconsistent stored ledger for instrument {id}: {error:?}"
        ))
    })?;

    if !ledger.is_empty() || position.quantity != 0 {
        let reason = if !ledger.is_empty() {
            "has_transactions"
        } else {
            "nonzero_quantity"
        };
        crate::engine_warn!(
            "instrument delete rejected instrument_id={} symbol={} exchange={} transactions={} quantity={} reason={}",
            instrument.id,
            instrument.symbol,
            instrument.exchange,
            ledger.len(),
            position.quantity,
            reason
        );
        if let Err(error) = write.rollback().await {
            crate::engine_error!(
                "instrument delete rollback failed instrument_id={} reason={} error={}",
                instrument.id,
                reason,
                error
            );
        }
        return Err(ApiError::conflict(
            "instrument_not_deletable",
            "Instrument can only be deleted when it has no transactions and zero quantity.",
        )
        .with_details(json!({
            "instrument_id": instrument.id,
            "reason": reason,
            "transactions": ledger.len(),
            "quantity": position.quantity,
        })));
    }

    let provider_symbol_rows =
        provider_symbols::delete_by_instrument_id_in_tx(conn, instrument.id).await?;
    let price_rows = prices::delete_by_instrument_id_in_tx(conn, instrument.id).await?;
    fundamental_values::delete_by_instrument_in_tx(conn, instrument.id).await?;
    let deleted = instruments::delete_in_tx(conn, instrument.id).await?;
    if deleted == 0 {
        if let Err(error) = write.rollback().await {
            crate::engine_error!(
                "instrument delete rollback failed instrument_id={} error={}",
                instrument.id,
                error
            );
        }
        return Err(ApiError::not_found("instrument", id));
    }
    write.commit().await?;

    crate::engine_info!(
        "instrument deleted instrument_id={} symbol={} exchange={} provider_symbol_rows={} price_rows={}",
        instrument.id,
        instrument.symbol,
        instrument.exchange,
        provider_symbol_rows,
        price_rows
    );

    Ok(())
}
