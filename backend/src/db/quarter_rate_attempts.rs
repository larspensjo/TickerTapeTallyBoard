//! Rebuildable bookkeeping for quarter-end exchange-rate requests.
use super::RepoError;
use chrono::NaiveDate;
use sqlx::sqlite::SqliteConnection;

/// Reserve before provider I/O, so a failed or interrupted request counts today.
/// Returns false when this currency and quarter end were already asked for.
pub async fn begin(
    conn: &mut SqliteConnection,
    currency: &str,
    quarter_end: NaiveDate,
    day: NaiveDate,
) -> Result<bool, RepoError> {
    Ok(sqlx::query("INSERT INTO quarter_rate_attempts (currency, quarter_end, attempted_on) VALUES (?, ?, ?) ON CONFLICT DO NOTHING")
        .bind(currency)
        .bind(quarter_end.to_string())
        .bind(day.to_string())
        .execute(conn)
        .await?
        .rows_affected()
        == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::SqlitePool;

    #[tokio::test]
    async fn migration_0016_keeps_earlier_links_and_makes_them_due_once() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        let migrations = sqlx::migrate!("./migrations");
        let previous = sqlx::migrate::Migrator {
            migrations: migrations
                .iter()
                .filter(|migration| migration.version < 16)
                .cloned()
                .collect::<Vec<_>>()
                .into(),
            ..sqlx::migrate::Migrator::DEFAULT
        };
        previous.run(&pool).await.unwrap();
        for sql in [
            "INSERT INTO instruments (id, symbol, exchange, name, type, currency) VALUES (1, 'TEST', 'XSTO', 'Test', 'STOCK', 'SEK')",
            "INSERT INTO instrument_fundamentals_sources (instrument_id, provider_symbol, classification, origin, status, generation, last_success_at) VALUES (1, 'TEST', 'EQUITY', 'MANUAL', 'USABLE', 3, '2026-12-20T12:00:00Z')",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        migrations.run(&pool).await.unwrap();
        let link = crate::db::fundamentals_sources::find(&pool, 1)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((link.token.generation, link.answered_request_set), (3, 0));
        assert!(
            !include_bytes!("../../migrations/0016_company_figure_substitutes.sql")
                .contains(&b'\r')
        );
    }

    #[tokio::test]
    async fn one_request_per_currency_quarter_end_and_day() {
        let pool = crate::db::testing::memory_pool().await;
        let mut conn = pool.acquire().await.unwrap();
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let end = day("2026-09-30");
        for (currency, on, first) in [
            ("EUR", "2026-12-25", true),
            ("EUR", "2026-12-25", false),
            ("USD", "2026-12-25", true),
            ("EUR", "2026-12-26", true),
        ] {
            assert_eq!(
                begin(&mut conn, currency, end, day(on)).await.unwrap(),
                first
            );
        }
    }
}
