use std::str::FromStr;

use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnection, SqlitePool};

use crate::db::{transactions::TransactionRow, RepoError};
use crate::import::core::refresh_diff::{BatchRow, OtherRow, RefreshInputs, StoredRow};

// Include ledgers with no rows in the replaced batch: a mapped row may match a
// transaction in any existing instrument. Reading all ids also gives the global
// maximum for provisional ids in the same snapshot.
const LOAD_SQL: &str =
    "SELECT id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
    fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, note, \
    import_batch_id FROM transactions ORDER BY id";

pub async fn load_refresh_inputs(
    pool: &SqlitePool,
    batch_id: i64,
) -> Result<RefreshInputs, RepoError> {
    let mut conn = pool.acquire().await?;
    load_refresh_inputs_in_tx(&mut conn, batch_id).await
}

pub async fn load_refresh_inputs_in_tx(
    conn: &mut SqliteConnection,
    batch_id: i64,
) -> Result<RefreshInputs, RepoError> {
    let rows = sqlx::query_as::<_, TransactionRow>(LOAD_SQL)
        .fetch_all(conn)
        .await?;
    let mut inputs = RefreshInputs {
        batch_id,
        max_existing_id: rows.last().map_or(0, |row| row.id),
        ..RefreshInputs::default()
    };
    for row in rows {
        let ledger = row.to_ledger()?;
        let stored = StoredRow {
            instrument_id: row.instrument_id,
            brokerage: row.brokerage.map(|_| ledger.brokerage_base),
            ledger,
            currency: row.currency,
            brokerage_currency: row.brokerage_currency,
            source_value: row
                .source_value
                .as_deref()
                .map(Decimal::from_str)
                .transpose()
                .map_err(|error| {
                    RepoError::Decode(format!(
                        "transaction {} has invalid source_value: {error}",
                        row.id
                    ))
                })?,
            source_currency: row.source_currency,
            note: row.note,
            import_batch_id: row.import_batch_id,
        };
        if stored.import_batch_id == Some(batch_id) {
            inputs.batch_rows.push(BatchRow(stored));
        } else {
            inputs.other_rows.push(OtherRow(stored));
        }
    }
    Ok(inputs)
}

#[cfg(test)]
mod tests;
