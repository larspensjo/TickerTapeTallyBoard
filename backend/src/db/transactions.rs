use std::str::FromStr;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnection, SqlitePool};

use crate::db::RepoError;
use crate::domain::{LedgerTransaction, TransactionKind};

const LIST_SQL: &str =
    "SELECT id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
    fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, \
    note, import_batch_id FROM transactions ORDER BY trade_date DESC, id DESC";
const FIND_SQL: &str =
    "SELECT id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
    fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, \
    note, import_batch_id FROM transactions WHERE id = ?";
const LEDGER_FOR_INSTRUMENT_SQL: &str =
    "SELECT id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
    fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, \
    note, import_batch_id FROM transactions WHERE instrument_id = ? ORDER BY trade_date, id";
const ALL_FOR_HOLDINGS_SQL: &str =
    "SELECT id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
    fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, \
    note, import_batch_id FROM transactions ORDER BY instrument_id, trade_date, id";
const INSERT_SQL: &str = "INSERT INTO transactions \
             (instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, fx_rate_to_base, \
        brokerage, brokerage_currency, source_value, source_currency, note, import_batch_id) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, NULL, ?, NULL) RETURNING id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
       fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, \
       note, import_batch_id";
const INSERT_IMPORT_SQL: &str = "INSERT INTO transactions \
             (instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, fx_rate_to_base, \
        brokerage, brokerage_currency, source_value, source_currency, note, import_batch_id) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
       fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, \
       note, import_batch_id";
const INSERT_WITH_ID_SQL: &str = "INSERT INTO transactions \
             (id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, fx_rate_to_base, \
        brokerage, brokerage_currency, source_value, source_currency, note, import_batch_id) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
       fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, \
       note, import_batch_id";
const REPLACE_SQL: &str = "UPDATE transactions SET instrument_id = ?, type = ?, trade_date = ?, quantity = ?, \
             price = ?, dividend_per_share = ?, currency = ?, fx_rate_to_base = ?, brokerage = ?, brokerage_currency = ?, \
             note = ? WHERE id = ? RETURNING id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
       fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, \
       note, import_batch_id";
const INSTRUMENT_IDS_FOR_BATCH_SQL: &str =
    "SELECT DISTINCT instrument_id FROM transactions WHERE import_batch_id = ?";
const DELETE_BATCH_SQL: &str = "DELETE FROM transactions WHERE import_batch_id = ?";

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct TransactionRow {
    pub id: i64,
    pub instrument_id: i64,
    #[sqlx(rename = "type")]
    pub kind: String,
    pub trade_date: String,
    pub quantity: i64,
    pub price: Option<String>,
    pub dividend_per_share: Option<String>,
    pub currency: Option<String>,
    pub fx_rate_to_base: Option<String>,
    pub brokerage: Option<String>,
    pub brokerage_currency: Option<String>,
    pub source_value: Option<String>,
    pub source_currency: Option<String>,
    pub note: Option<String>,
    pub import_batch_id: Option<i64>,
}

impl TransactionRow {
    /// Convert the stored row into a pure domain transaction for derivation.
    pub fn to_ledger(&self) -> Result<LedgerTransaction, RepoError> {
        let kind = TransactionKind::from_db_str(&self.kind).ok_or_else(|| {
            RepoError::Decode(format!("unknown transaction type {:?}", self.kind))
        })?;
        let trade_date = NaiveDate::parse_from_str(&self.trade_date, "%Y-%m-%d")
            .map_err(|e| RepoError::Decode(format!("bad trade_date {:?}: {e}", self.trade_date)))?;
        Ok(LedgerTransaction {
            id: self.id,
            trade_date,
            kind,
            quantity: self.quantity,
            price: parse_decimal(self.price.as_deref())?,
            dividend_per_share: parse_decimal(self.dividend_per_share.as_deref())?,
            fx_rate_to_base: parse_decimal(self.fx_rate_to_base.as_deref())?.or_else(|| {
                self.currency
                    .as_deref()
                    .filter(|currency| currency.eq_ignore_ascii_case("SEK"))
                    .map(|_| Decimal::ONE)
            }),
            brokerage_base: parse_decimal(self.brokerage.as_deref())?.unwrap_or(Decimal::ZERO),
        })
    }
}

fn parse_decimal(value: Option<&str>) -> Result<Option<Decimal>, RepoError> {
    value
        .map(|raw| {
            Decimal::from_str(raw)
                .map_err(|e| RepoError::Decode(format!("bad decimal {raw:?}: {e}")))
        })
        .transpose()
}

/// Persistable transaction fields. `quantity` is the signed position effect.
#[derive(Clone, Debug)]
pub struct NewTransaction {
    pub instrument_id: i64,
    pub kind: TransactionKind,
    pub trade_date: NaiveDate,
    pub quantity: i64,
    pub price: Option<Decimal>,
    pub dividend_per_share: Option<Decimal>,
    pub currency: Option<String>,
    pub fx_rate_to_base: Option<Decimal>,
    pub brokerage: Option<Decimal>,
    pub note: Option<String>,
}

/// Import insert payload: editable fields plus audit/batch columns.
#[derive(Clone, Debug)]
pub struct NewImportTransaction {
    pub instrument_id: i64,
    pub kind: TransactionKind,
    pub trade_date: NaiveDate,
    pub quantity: i64,
    pub price: Option<Decimal>,
    pub dividend_per_share: Option<Decimal>,
    pub currency: Option<String>,
    pub fx_rate_to_base: Option<Decimal>,
    pub brokerage: Option<Decimal>,
    pub brokerage_currency: Option<String>,
    pub source_value: Option<Decimal>,
    pub source_currency: Option<String>,
    pub note: Option<String>,
    pub import_batch_id: i64,
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<TransactionRow>, RepoError> {
    let rows = sqlx::query_as::<_, TransactionRow>(LIST_SQL)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

pub async fn find(pool: &SqlitePool, id: i64) -> Result<Option<TransactionRow>, RepoError> {
    let row = sqlx::query_as::<_, TransactionRow>(FIND_SQL)
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

pub async fn find_in_tx(
    conn: &mut SqliteConnection,
    id: i64,
) -> Result<Option<TransactionRow>, RepoError> {
    let row = sqlx::query_as::<_, TransactionRow>(FIND_SQL)
        .bind(id)
        .fetch_optional(conn)
        .await?;
    Ok(row)
}

/// All of one instrument's transactions as domain rows, ordered `(trade_date, id)`.
pub async fn ledger_for_instrument(
    pool: &SqlitePool,
    instrument_id: i64,
) -> Result<Vec<LedgerTransaction>, RepoError> {
    let rows = sqlx::query_as::<_, TransactionRow>(LEDGER_FOR_INSTRUMENT_SQL)
        .bind(instrument_id)
        .fetch_all(pool)
        .await?;
    rows.iter().map(TransactionRow::to_ledger).collect()
}

/// One instrument's stored ledger inside a caller-managed transaction.
pub async fn ledger_for_instrument_in_tx(
    conn: &mut SqliteConnection,
    instrument_id: i64,
) -> Result<Vec<LedgerTransaction>, RepoError> {
    let rows = sqlx::query_as::<_, TransactionRow>(LEDGER_FOR_INSTRUMENT_SQL)
        .bind(instrument_id)
        .fetch_all(&mut *conn)
        .await?;
    rows.iter().map(TransactionRow::to_ledger).collect()
}

/// All transactions ordered for deriving holdings across instruments in memory.
pub async fn all_for_holdings(pool: &SqlitePool) -> Result<Vec<TransactionRow>, RepoError> {
    let rows = sqlx::query_as::<_, TransactionRow>(ALL_FOR_HOLDINGS_SQL)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Current maximum transaction id on the caller's connection, or 0 when empty.
pub async fn max_id_in_tx(conn: &mut SqliteConnection) -> Result<i64, RepoError> {
    let max: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM transactions")
        .fetch_one(conn)
        .await?;
    Ok(max)
}

/// Insert a manual row when seeding demo data or setting up test fixtures.
pub async fn insert(pool: &SqlitePool, new: &NewTransaction) -> Result<TransactionRow, RepoError> {
    let mut conn = pool.acquire().await?;
    insert_manual_in_tx(&mut conn, new).await
}

pub async fn insert_manual_in_tx(
    conn: &mut SqliteConnection,
    new: &NewTransaction,
) -> Result<TransactionRow, RepoError> {
    let row = sqlx::query_as::<_, TransactionRow>(INSERT_SQL)
        .bind(new.instrument_id)
        .bind(new.kind.as_db_str())
        .bind(new.trade_date.format("%Y-%m-%d").to_string())
        .bind(new.quantity)
        .bind(new.price.map(|d| d.to_string()))
        .bind(new.dividend_per_share.map(|d| d.to_string()))
        .bind(new.currency.clone())
        .bind(new.fx_rate_to_base.map(|d| d.to_string()))
        .bind(new.brokerage.map(|d| d.to_string()))
        .bind(new.brokerage.map(|_| "SEK"))
        .bind(new.note.clone())
        .fetch_one(conn)
        .await?;
    Ok(row)
}

pub async fn insert_in_tx(
    conn: &mut SqliteConnection,
    new: &NewImportTransaction,
) -> Result<TransactionRow, RepoError> {
    let row = sqlx::query_as::<_, TransactionRow>(INSERT_IMPORT_SQL)
        .bind(new.instrument_id)
        .bind(new.kind.as_db_str())
        .bind(new.trade_date.format("%Y-%m-%d").to_string())
        .bind(new.quantity)
        .bind(new.price.map(|d| d.to_string()))
        .bind(new.dividend_per_share.map(|d| d.to_string()))
        .bind(new.currency.clone())
        .bind(new.fx_rate_to_base.map(|d| d.to_string()))
        .bind(new.brokerage.map(|d| d.to_string()))
        .bind(new.brokerage_currency.clone())
        .bind(new.source_value.map(|d| d.to_string()))
        .bind(new.source_currency.clone())
        .bind(new.note.clone())
        .bind(new.import_batch_id)
        .fetch_one(&mut *conn)
        .await?;
    Ok(row)
}

/// Full replacement of the editable fields. Audit/import columns are left intact.
pub async fn replace_in_tx(
    conn: &mut SqliteConnection,
    id: i64,
    new: &NewTransaction,
) -> Result<TransactionRow, RepoError> {
    let row = sqlx::query_as::<_, TransactionRow>(REPLACE_SQL)
        .bind(new.instrument_id)
        .bind(new.kind.as_db_str())
        .bind(new.trade_date.format("%Y-%m-%d").to_string())
        .bind(new.quantity)
        .bind(new.price.map(|d| d.to_string()))
        .bind(new.dividend_per_share.map(|d| d.to_string()))
        .bind(new.currency.clone())
        .bind(new.fx_rate_to_base.map(|d| d.to_string()))
        .bind(new.brokerage.map(|d| d.to_string()))
        .bind(new.brokerage.map(|_| "SEK"))
        .bind(new.note.clone())
        .bind(id)
        .fetch_one(conn)
        .await?;
    Ok(row)
}

pub async fn delete_in_tx(conn: &mut SqliteConnection, id: i64) -> Result<u64, RepoError> {
    let result = sqlx::query("DELETE FROM transactions WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(result.rows_affected())
}

/// Distinct instrument ids touched by one import batch.
pub async fn instrument_ids_for_batch(
    conn: &mut SqliteConnection,
    batch_id: i64,
) -> Result<Vec<i64>, RepoError> {
    let ids: Vec<(i64,)> = sqlx::query_as(INSTRUMENT_IDS_FOR_BATCH_SQL)
        .bind(batch_id)
        .fetch_all(&mut *conn)
        .await?;
    Ok(ids.into_iter().map(|(id,)| id).collect())
}

/// Delete every transaction in a batch inside a caller-managed transaction.
pub async fn delete_batch_in_tx(
    conn: &mut SqliteConnection,
    batch_id: i64,
) -> Result<u64, RepoError> {
    let result = sqlx::query(DELETE_BATCH_SQL)
        .bind(batch_id)
        .execute(&mut *conn)
        .await?;
    Ok(result.rows_affected())
}

/// Delete a single transaction only if it belongs to the refreshed batch.
pub async fn delete_batch_row_in_tx(
    conn: &mut SqliteConnection,
    batch_id: i64,
    id: i64,
) -> Result<(), RepoError> {
    let result = sqlx::query("DELETE FROM transactions WHERE id = ? AND import_batch_id = ?")
        .bind(id)
        .bind(batch_id)
        .execute(conn)
        .await?;
    if result.rows_affected() == 0 {
        return Err(sqlx::Error::RowNotFound.into());
    }
    Ok(())
}

pub struct SettlementFields<'a> {
    pub fx_rate_to_base: Decimal,
    pub source_value: Option<Decimal>,
    pub source_currency: Option<&'a str>,
    pub brokerage: Option<Decimal>,
    pub brokerage_currency: Option<&'a str>,
}

/// Fill absent settlement fields without overwriting hand edits.
pub async fn fill_settlement_in_tx(
    conn: &mut SqliteConnection,
    batch_id: i64,
    id: i64,
    fields: SettlementFields<'_>,
) -> Result<(), RepoError> {
    let result = sqlx::query(
        "UPDATE transactions SET fx_rate_to_base = ?, \
         source_value = COALESCE(source_value, ?), source_currency = COALESCE(source_currency, ?), \
         brokerage = COALESCE(brokerage, ?), brokerage_currency = COALESCE(brokerage_currency, ?) \
         WHERE id = ? AND import_batch_id = ? AND fx_rate_to_base IS NULL",
    )
    .bind(fields.fx_rate_to_base.to_string())
    .bind(fields.source_value.map(|value| value.to_string()))
    .bind(fields.source_currency)
    .bind(fields.brokerage.map(|value| value.to_string()))
    .bind(fields.brokerage_currency)
    .bind(id)
    .bind(batch_id)
    .execute(conn)
    .await?;
    if result.rows_affected() == 0 {
        return Err(sqlx::Error::RowNotFound.into());
    }
    Ok(())
}

/// Insert an imported transaction with an explicit id to preserve its same-day ordering
/// identity during a refresh. All other fields follow the same convention as `insert_in_tx`.
pub async fn insert_with_id_in_tx(
    conn: &mut SqliteConnection,
    explicit_id: i64,
    new: &NewImportTransaction,
) -> Result<TransactionRow, RepoError> {
    let row = sqlx::query_as::<_, TransactionRow>(INSERT_WITH_ID_SQL)
        .bind(explicit_id)
        .bind(new.instrument_id)
        .bind(new.kind.as_db_str())
        .bind(new.trade_date.format("%Y-%m-%d").to_string())
        .bind(new.quantity)
        .bind(new.price.map(|d| d.to_string()))
        .bind(new.dividend_per_share.map(|d| d.to_string()))
        .bind(new.currency.clone())
        .bind(new.fx_rate_to_base.map(|d| d.to_string()))
        .bind(new.brokerage.map(|d| d.to_string()))
        .bind(new.brokerage_currency.clone())
        .bind(new.source_value.map(|d| d.to_string()))
        .bind(new.source_currency.clone())
        .bind(new.note.clone())
        .bind(new.import_batch_id)
        .fetch_one(&mut *conn)
        .await?;
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn sek_row_without_rate_reads_as_rate_one() {
        let mut row = TransactionRow {
            id: 1,
            instrument_id: 1,
            kind: "BUY".to_owned(),
            trade_date: "2026-06-01".to_owned(),
            quantity: 3,
            price: Some("100".to_owned()),
            dividend_per_share: None,
            currency: None,
            fx_rate_to_base: None,
            brokerage: None,
            brokerage_currency: None,
            source_value: None,
            source_currency: None,
            note: None,
            import_batch_id: None,
        };
        for currency in ["SEK", "sek", "Sek"] {
            row.currency = Some(currency.to_owned());
            assert_eq!(
                row.to_ledger().expect("SEK buy").fx_rate_to_base,
                Some(Decimal::ONE),
                "a stored {currency:?} buy without FX should derive at rate one"
            );
        }

        for currency in ["USD", "GBp"] {
            row.currency = Some(currency.to_owned());
            assert_eq!(
                row.to_ledger().expect("buy").fx_rate_to_base,
                None,
                "a stored {currency} buy without FX should have no rate"
            );
        }

        row.currency = Some("SEK".to_owned());
        row.fx_rate_to_base = Some("1.25".to_owned());
        assert_eq!(
            row.to_ledger().expect("SEK buy").fx_rate_to_base,
            Some(dec!(1.25)),
            "an explicit SEK rate should be preserved"
        );
    }
}
