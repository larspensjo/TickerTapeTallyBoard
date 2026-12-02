use chrono::NaiveDate;
use sqlx::SqlitePool;

use crate::import::core::ignore_list::IgnoreEntry;

use super::RepoError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IgnoreOutcome {
    Ignored,
    HasLedgerRows,
}

pub async fn list(_pool: &SqlitePool) -> Result<Vec<IgnoreEntry>, RepoError> {
    unimplemented!("import ignore list")
}

pub async fn ignore_if_unused(
    _pool: &SqlitePool,
    _isin: &str,
    _name: &str,
    _today: NaiveDate,
) -> Result<IgnoreOutcome, RepoError> {
    unimplemented!("import ignore list")
}

pub async fn unignore(_pool: &SqlitePool, _isin: &str) -> Result<bool, RepoError> {
    unimplemented!("import ignore list")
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
    #[ignore = "fixed by the import ignore list"]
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
    #[ignore = "fixed by the import ignore list"]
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
