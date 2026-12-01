use chrono::{DateTime, NaiveDate, Utc};
use sqlx::sqlite::SqlitePool;

use crate::{
    db::{prices, provider_symbols, RepoError},
    domain::{
        pick_latest_on_or_before_by_date, pick_previous_before, resolve_price_series,
        PriceCandidate, ProviderCode,
    },
    providers::{MarketDataProvider, PRICE_PROVIDER_PRECEDENCE},
};

#[derive(Clone, Debug)]
pub struct PriceSourceMapping {
    pub provider: MarketDataProvider,
    pub provider_symbol: String,
    pub asset_class: Option<String>,
    pub currency: Option<String>,
}

pub async fn enabled_price_sources(
    pool: &SqlitePool,
    instrument_id: i64,
) -> Result<Vec<PriceSourceMapping>, RepoError> {
    let mut sources = Vec::new();
    for provider in PRICE_PROVIDER_PRECEDENCE {
        let mapping =
            provider_symbols::find_by_instrument_provider(pool, instrument_id, *provider).await?;
        if let Some(mapping) = mapping.filter(|mapping| mapping.enabled) {
            sources.push(PriceSourceMapping {
                provider: mapping.provider,
                provider_symbol: mapping.provider_symbol,
                asset_class: mapping.asset_class,
                currency: mapping.currency,
            });
        }
    }
    Ok(sources)
}

pub async fn has_price_coverage(pool: &SqlitePool, instrument_id: i64) -> Result<bool, RepoError> {
    Ok(!enabled_price_sources(pool, instrument_id).await?.is_empty())
}

pub async fn effective_series(
    pool: &SqlitePool,
    instrument_id: i64,
    instrument_currency: &str,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
) -> Result<Vec<PriceCandidate>, RepoError> {
    let sources = enabled_price_sources(pool, instrument_id).await?;
    let mut series = Vec::with_capacity(sources.len());
    for source in &sources {
        let rows =
            prices::list_for_instrument_in_range(pool, instrument_id, source.provider, from, to)
                .await?;
        series.push(
            rows.into_iter()
                .map(|row| price_candidate(instrument_id, Some(instrument_currency), &row))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    let slices: Vec<&[PriceCandidate]> = series.iter().map(Vec::as_slice).collect();
    Ok(resolve_price_series(&slices))
}

pub async fn effective_latest_on_or_before(
    pool: &SqlitePool,
    instrument_id: i64,
    date: NaiveDate,
) -> Result<Option<PriceCandidate>, RepoError> {
    let sources = enabled_price_sources(pool, instrument_id).await?;
    Ok(winning_close(pool, instrument_id, date, &sources, |row| {
        price_candidate(instrument_id, None, row)
    })
    .await?
    .map(|(_, candidate)| candidate))
}

pub(crate) struct QuarterClose {
    pub candidate: PriceCandidate,
    pub provider: MarketDataProvider,
    pub fetched_at: DateTime<Utc>,
}

pub(crate) async fn effective_quarter_end_close(
    pool: &SqlitePool,
    instrument_id: i64,
    period_end: NaiveDate,
    sources: &[PriceSourceMapping],
) -> Result<Option<QuarterClose>, RepoError> {
    let Some((row, candidate)) = winning_close(pool, instrument_id, period_end, sources, |row| {
        decode_price_candidate(row)
            .map_err(|(field, error)| quarter_close_decode_error(row.id, field, error))
    })
    .await?
    else {
        return Ok(None);
    };
    let fetched_at = DateTime::parse_from_rfc3339(&row.fetched_at)
        .map_err(|error| quarter_close_decode_error(row.id, "fetched_at", error))?;
    Ok(Some(QuarterClose {
        candidate,
        provider: row.provider,
        fetched_at: fetched_at.with_timezone(&Utc),
    }))
}

fn quarter_close_decode_error(
    row_id: i64,
    field: &str,
    error: impl std::fmt::Display,
) -> RepoError {
    RepoError::Decode(format!("row_id={row_id} field={field} error={error}"))
}

async fn winning_close(
    pool: &SqlitePool,
    instrument_id: i64,
    date: NaiveDate,
    sources: &[PriceSourceMapping],
    decode: impl Fn(&prices::PriceRow) -> Result<PriceCandidate, RepoError>,
) -> Result<Option<(prices::PriceRow, PriceCandidate)>, RepoError> {
    let mut candidates = Vec::with_capacity(sources.len());
    for source in sources {
        if let Some(row) =
            prices::find_latest_on_or_before(pool, instrument_id, source.provider, date).await?
        {
            let candidate = decode(&row)?;
            candidates.push((row, candidate));
        }
    }
    Ok(pick_latest_on_or_before_by_date(
        candidates,
        |(_, candidate)| candidate.date,
    ))
}

pub async fn effective_previous_before(
    pool: &SqlitePool,
    instrument_id: i64,
    before_date: NaiveDate,
) -> Result<Option<PriceCandidate>, RepoError> {
    let sources = enabled_price_sources(pool, instrument_id).await?;
    let mut candidates = Vec::with_capacity(sources.len());
    for source in &sources {
        let candidate =
            prices::find_previous_before(pool, instrument_id, source.provider, before_date)
                .await?
                .map(|row| price_candidate(instrument_id, None, &row))
                .transpose()?;
        candidates.push(candidate);
    }
    Ok(pick_previous_before(&candidates))
}

fn price_candidate(
    instrument_id: i64,
    instrument_currency: Option<&str>,
    row: &prices::PriceRow,
) -> Result<PriceCandidate, RepoError> {
    let candidate = decode_price_candidate(row).map_err(|(field, error)| {
        crate::engine_error!(
            "effective price decode failure instrument_id={instrument_id} row_id={} field={field} error={error}",
            row.id
        );
        RepoError::Decode(format!(
            "price row {} for instrument {instrument_id} has invalid {field}: {error}",
            row.id
        ))
    })?;
    if let Some(instrument_currency) = instrument_currency {
        if !row.currency.eq_ignore_ascii_case(instrument_currency) {
            crate::engine_warn!(
                "price-history currency mismatch instrument_id={} row_id={} row_currency={:?} instrument_currency={:?}",
                instrument_id,
                row.id,
                row.currency,
                instrument_currency
            );
        }
    }
    Ok(candidate)
}

fn decode_price_candidate(
    row: &prices::PriceRow,
) -> Result<PriceCandidate, (&'static str, RepoError)> {
    Ok(PriceCandidate {
        date: row.date_value().map_err(|error| ("date", error))?,
        close: row.close_decimal().map_err(|error| ("close", error))?,
        currency: row.currency.clone(),
        source: ProviderCode::new(row.provider.as_str()),
    })
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use rust_decimal_macros::dec;

    use super::*;
    use crate::{
        db::{instruments, prices, provider_symbols, testing},
        providers::MarketDataProvider,
    };

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 6, day).expect("valid date")
    }

    async fn instrument(pool: &SqlitePool) -> i64 {
        instruments::upsert(
            pool,
            &instruments::NewInstrument {
                symbol: "MSFT".to_owned(),
                exchange: "NASDAQ".to_owned(),
                name: "Microsoft".to_owned(),
                kind: "STOCK".to_owned(),
                currency: "USD".to_owned(),
                isin: None,
            },
        )
        .await
        .expect("instrument")
        .0
        .id
    }

    async fn mapping(
        pool: &SqlitePool,
        instrument_id: i64,
        provider: MarketDataProvider,
        enabled: bool,
    ) {
        provider_symbols::upsert(
            pool,
            &provider_symbols::NewProviderSymbol {
                instrument_id,
                provider,
                provider_symbol: "MSFT".to_owned(),
                asset_class: None,
                currency: Some("USD".to_owned()),
                enabled,
                created_at: "2026-06-16T08:00:00Z".to_owned(),
                updated_at: "2026-06-16T08:00:00Z".to_owned(),
            },
        )
        .await
        .expect("mapping");
    }

    async fn price(
        pool: &SqlitePool,
        instrument_id: i64,
        provider: MarketDataProvider,
        day: u32,
        close: rust_decimal::Decimal,
        fetched_at: &str,
    ) -> prices::PriceRow {
        prices::upsert(
            pool,
            &prices::NewPrice {
                instrument_id,
                provider,
                provider_symbol: "MSFT".to_owned(),
                date: d(day),
                close,
                currency: "USD".to_owned(),
                fetched_at: fetched_at.to_owned(),
            },
        )
        .await
        .expect("price")
    }

    #[tokio::test]
    async fn disabled_or_missing_mapping_excludes_provider_rows() {
        let pool = testing::memory_pool().await;
        let id = instrument(&pool).await;
        price(
            &pool,
            id,
            MarketDataProvider::Yahoo,
            10,
            dec!(100),
            "2026-06-16T08:00:00Z",
        )
        .await;
        assert!(effective_series(&pool, id, "USD", None, None)
            .await
            .expect("series")
            .is_empty());

        mapping(&pool, id, MarketDataProvider::Yahoo, false).await;
        assert!(effective_series(&pool, id, "USD", None, None)
            .await
            .expect("series")
            .is_empty());
        let sources = enabled_price_sources(&pool, id).await.unwrap();
        assert!(effective_quarter_end_close(&pool, id, d(12), &sources)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn malformed_price_row_is_a_decode_error() {
        let pool = testing::memory_pool().await;
        let id = instrument(&pool).await;
        mapping(&pool, id, MarketDataProvider::Yahoo, true).await;
        sqlx::query("INSERT INTO prices (instrument_id, provider, provider_symbol, date, close, currency, fetched_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(id)
            .bind(MarketDataProvider::Yahoo.as_str())
            .bind("MSFT")
            .bind("not-a-date")
            .bind("100")
            .bind("USD")
            .bind("2026-06-16T08:00:00Z")
            .execute(&pool)
            .await
            .expect("row inserts");

        assert!(matches!(
            effective_series(&pool, id, "USD", None, None).await,
            Err(RepoError::Decode(_))
        ));
    }

    #[tokio::test]
    async fn quarter_end_uses_newest_enabled_source_and_breaks_ties_by_precedence() {
        let pool = testing::memory_pool().await;
        let id = instrument(&pool).await;
        let yahoo = MarketDataProvider::Yahoo;
        let nordic = MarketDataProvider::NasdaqNordic;
        mapping(&pool, id, yahoo, true).await;
        mapping(&pool, id, nordic, true).await;
        price(&pool, id, yahoo, 10, dec!(100), "2026-06-16T08:00:00Z").await;
        // The timestamp for this same-date losing row must never be decoded.
        let losing_row = price(&pool, id, nordic, 10, dec!(91), "invalid").await;
        price(
            &pool,
            id,
            nordic,
            11,
            dec!(110),
            "2026-06-16T00:30:00+02:00",
        )
        .await;

        let sources = enabled_price_sources(&pool, id).await.unwrap();
        for (day, provider, close, fetched_day) in
            [(10, yahoo, dec!(100), 16), (11, nordic, dec!(110), 15)]
        {
            let quarter = effective_quarter_end_close(&pool, id, d(day), &sources)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(quarter.provider, provider);
            assert_eq!(quarter.candidate.source.as_str(), provider.as_str());
            assert_eq!(quarter.candidate.date, d(day));
            assert_eq!(quarter.candidate.close, close);
            assert_eq!(quarter.fetched_at.date_naive(), d(fetched_day));
            assert_eq!(
                effective_latest_on_or_before(&pool, id, d(day))
                    .await
                    .unwrap(),
                Some(quarter.candidate),
            );
        }

        // The losing row's close still has to decode for either lookup.
        sqlx::query("UPDATE prices SET close = 'invalid' WHERE id = ?")
            .bind(losing_row.id)
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            effective_latest_on_or_before(&pool, id, d(10)).await,
            Err(RepoError::Decode(message)) if message.contains("invalid close")
        ));
        assert!(matches!(
            effective_quarter_end_close(&pool, id, d(10), &sources).await,
            Err(RepoError::Decode(message)) if message.contains("field=close")
        ));

        mapping(&pool, id, nordic, false).await;
        let sources = enabled_price_sources(&pool, id).await.unwrap();
        let quarter = effective_quarter_end_close(&pool, id, d(11), &sources)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(quarter.provider, yahoo);
        assert_eq!(quarter.candidate.date, d(10));
        assert_eq!(quarter.candidate.close, dec!(100));
    }

    #[tokio::test]
    async fn malformed_winning_fetch_time_only_fails_quarter_close() {
        let pool = testing::memory_pool().await;
        let id = instrument(&pool).await;
        let yahoo = MarketDataProvider::Yahoo;
        mapping(&pool, id, yahoo, true).await;
        price(&pool, id, yahoo, 10, dec!(100), "invalid").await;

        let legacy = effective_latest_on_or_before(&pool, id, d(12))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(legacy.date, d(10));
        assert_eq!(legacy.close, dec!(100));
        assert_eq!(legacy.source.as_str(), yahoo.as_str());
        let sources = enabled_price_sources(&pool, id).await.unwrap();
        assert!(matches!(
            effective_quarter_end_close(&pool, id, d(12), &sources).await,
            Err(RepoError::Decode(message)) if message.contains("fetched_at")
        ));
    }
}
