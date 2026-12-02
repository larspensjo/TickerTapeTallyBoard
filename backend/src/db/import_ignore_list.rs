use chrono::NaiveDate;
use sqlx::{Executor, Sqlite, SqlitePool};

use crate::import::core::ignore_list::IgnoreEntry;

use super::RepoError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IgnoreOutcome {
    Ignored,
    HasLedgerRows,
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<IgnoreEntry>, RepoError> {
    sqlx::query_as("SELECT isin, name, ignored_on FROM import_ignore_list ORDER BY isin")
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(decode_entry)
        .collect()
}

pub async fn find<'e>(
    executor: impl Executor<'e, Database = Sqlite>,
    isin: &str,
) -> Result<IgnoreEntry, RepoError> {
    let row =
        sqlx::query_as("SELECT isin, name, ignored_on FROM import_ignore_list WHERE isin = ?")
            .bind(isin)
            .fetch_one(executor)
            .await?;
    decode_entry(row)
}

pub async fn ignore_if_unused<'e>(
    executor: impl Executor<'e, Database = Sqlite>,
    isin: &str,
    name: &str,
    today: NaiveDate,
) -> Result<IgnoreOutcome, RepoError> {
    let result = sqlx::query(
        "INSERT INTO import_ignore_list (isin, name, ignored_on)
         SELECT ?1, ?2, ?3
         WHERE NOT EXISTS (
             SELECT 1
             FROM instruments AS instrument
             JOIN transactions AS ledger ON ledger.instrument_id = instrument.id
             WHERE instrument.isin = ?1 COLLATE NOCASE
                OR (instrument.isin IS NULL
                    AND instrument.exchange = 'AVANZA' COLLATE NOCASE
                    AND instrument.symbol = ?1 COLLATE NOCASE)
         )
         ON CONFLICT(isin) DO UPDATE SET name = excluded.name",
    )
    .bind(isin)
    .bind(name)
    .bind(today.to_string())
    .execute(executor)
    .await?;
    Ok(if result.rows_affected() == 0 {
        IgnoreOutcome::HasLedgerRows
    } else {
        IgnoreOutcome::Ignored
    })
}

pub async fn unignore(pool: &SqlitePool, isin: &str) -> Result<bool, RepoError> {
    let result = sqlx::query("DELETE FROM import_ignore_list WHERE isin = ?")
        .bind(isin)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

fn decode_entry(
    (isin, name, ignored_on): (String, String, String),
) -> Result<IgnoreEntry, RepoError> {
    let ignored_on = ignored_on
        .parse()
        .map_err(|error| RepoError::Decode(format!("import ignore list {isin} date: {error}")))?;
    Ok(IgnoreEntry {
        isin,
        name,
        ignored_on,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{
        instruments::{self, NewInstrument},
        testing::memory_pool,
        transactions::{self, NewTransaction},
    };
    use crate::domain::TransactionKind;
    use rust_decimal_macros::dec;

    const STOCK: &str = "US0000000001";
    const FUND: &str = "SE0000000002";
    const ETF: &str = "IE0000000003";

    fn day(day_of_month: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 1, day_of_month).expect("test day")
    }

    async fn seed_instrument(
        pool: &SqlitePool,
        exchange: &str,
        symbol: &str,
        isin: Option<&str>,
    ) -> i64 {
        let (row, created) = instruments::upsert(
            pool,
            &NewInstrument {
                symbol: symbol.to_owned(),
                exchange: exchange.to_owned(),
                name: "Synthetic Instrument".to_owned(),
                kind: "STOCK".to_owned(),
                currency: "SEK".to_owned(),
                isin: isin.map(str::to_owned),
            },
        )
        .await
        .expect("seed instrument");
        assert!(created);
        row.id
    }

    async fn seed_manual_buy(pool: &SqlitePool, instrument_id: i64) {
        transactions::insert(
            pool,
            &NewTransaction {
                instrument_id,
                kind: TransactionKind::Buy,
                trade_date: day(5),
                quantity: 2,
                price: Some(dec!(10)),
                dividend_per_share: None,
                currency: Some("SEK".to_owned()),
                fx_rate_to_base: Some(dec!(1)),
                brokerage: None,
                note: None,
            },
        )
        .await
        .expect("seed manual buy");
    }

    #[tokio::test]
    async fn migration_0015_is_additive_and_keeps_prior_checksums_and_new_sql_lf() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        let migrations = sqlx::migrate!("./migrations");
        let previous = sqlx::migrate::Migrator {
            migrations: migrations
                .iter()
                .filter(|migration| migration.version < 15)
                .cloned()
                .collect::<Vec<_>>()
                .into(),
            ..sqlx::migrate::Migrator::DEFAULT
        };
        previous.run(&pool).await.unwrap();
        let instrument_id = seed_instrument(&pool, "AVANZA", STOCK, Some(STOCK)).await;
        seed_manual_buy(&pool, instrument_id).await;
        let before: Vec<(i64, Vec<u8>)> =
            sqlx::query_as("SELECT version, checksum FROM _sqlx_migrations ORDER BY version")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(before.last().unwrap().0, 14);

        migrations.run(&pool).await.unwrap();
        let after: Vec<(i64, Vec<u8>)> = sqlx::query_as(
            "SELECT version, checksum FROM _sqlx_migrations WHERE version < 15 ORDER BY version",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(before, after);
        assert!(
            !include_bytes!("../../migrations/0015_create_import_ignore_list.sql").contains(&b'\r')
        );
        assert!(list(&pool).await.unwrap().is_empty());
        assert_eq!(
            transactions::ledger_for_instrument(&pool, instrument_id)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn ignore_if_unused_keeps_the_first_day_and_unignore_reports_removal() {
        let pool = memory_pool().await;
        assert_eq!(
            ignore_if_unused(&pool, FUND, "Synthetic Fund", day(10))
                .await
                .expect("ignore fund"),
            IgnoreOutcome::Ignored
        );
        assert_eq!(
            ignore_if_unused(&pool, FUND, "Renamed Synthetic Fund", day(13))
                .await
                .expect("repeat ignore"),
            IgnoreOutcome::Ignored
        );
        assert_eq!(
            list(&pool).await.expect("list ignored securities"),
            vec![IgnoreEntry {
                isin: FUND.to_owned(),
                name: "Renamed Synthetic Fund".to_owned(),
                ignored_on: day(10),
            }]
        );
        assert!(unignore(&pool, FUND).await.expect("remove entry"));
        assert!(!unignore(&pool, FUND).await.expect("remove absent entry"));
        assert!(list(&pool).await.expect("list after removal").is_empty());
    }

    #[tokio::test]
    async fn ignore_if_unused_sees_rows_under_importer_identity() {
        let pool = memory_pool().await;
        let stock = seed_instrument(&pool, "NASDAQ", "SYNSTK", Some("us0000000001")).await;
        let etf = seed_instrument(&pool, "AVANZA", ETF, None).await;
        seed_instrument(&pool, "AVANZA", FUND, Some(FUND)).await;
        seed_manual_buy(&pool, stock).await;
        seed_manual_buy(&pool, etf).await;

        for isin in [STOCK, ETF] {
            assert_eq!(
                ignore_if_unused(&pool, isin, "Synthetic With Rows", day(10))
                    .await
                    .expect("check importer identity"),
                IgnoreOutcome::HasLedgerRows,
                "{isin}"
            );
        }
        assert!(list(&pool).await.expect("list after refusals").is_empty());
        assert_eq!(
            ignore_if_unused(&pool, FUND, "Synthetic Index Fund", day(10))
                .await
                .expect("ignore zero-transaction instrument"),
            IgnoreOutcome::Ignored
        );
    }
}
