use chrono::NaiveDate;
use rust_decimal::Decimal;
use sqlx::sqlite::SqlitePool;

use crate::{
    db::{fx_rates, instruments, market_data_runs, provider_symbols, transactions},
    domain::currency::subunit_of,
    market_data::{
        effective_prices::{self, PriceSourceMapping},
        refresh::{group_transactions, position_for_instrument},
    },
    providers::{BASE_FX_PROVIDER, PRICE_PROVIDER_PRECEDENCE},
};

use super::refresh_contract::{
    InstrumentMarketDataStatus, MarketDataError, PriceSnapshotState, PriceSourceStatus,
    PriceStatusResponse, RefreshRunSummary,
};

const SEK: &str = "SEK";

pub(super) async fn price_status(
    pool: &SqlitePool,
    today: NaiveDate,
    refreshing: bool,
    active_run: Option<RefreshRunSummary>,
) -> Result<PriceStatusResponse, MarketDataError> {
    let latest_run = if refreshing {
        active_run
    } else {
        latest_run_summary(pool).await?
    };

    let instruments = instruments::list(pool).await?;
    let transactions = transactions::all_for_holdings(pool).await?;
    let grouped = group_transactions(transactions);

    let mut readiness = Vec::new();
    for instrument in instruments {
        let position = position_for_instrument(&grouped, instrument.id)?;

        let price_sources = all_price_sources(pool, instrument.id).await?;
        let enabled_sources = effective_prices::enabled_price_sources(pool, instrument.id).await?;

        let latest_price =
            latest_price_snapshot(pool, &instrument, &enabled_sources, today).await?;
        let effective_price_source = latest_price.provider.clone();

        let latest_fx = latest_fx_snapshot(pool, &instrument.currency, today).await?;

        readiness.push(InstrumentMarketDataStatus {
            instrument_id: instrument.id,
            exchange: instrument.exchange,
            symbol: instrument.symbol,
            currency: instrument.currency,
            price_sources,
            effective_price_source,
            open_quantity: position.quantity,
            latest_price,
            latest_fx,
        });
    }

    Ok(PriceStatusResponse {
        refreshing,
        latest_run,
        instruments: readiness,
    })
}

async fn latest_run_summary(
    pool: &SqlitePool,
) -> Result<Option<RefreshRunSummary>, MarketDataError> {
    let row = market_data_runs::latest(pool).await?;
    Ok(row.map(super::refresh::run_summary))
}

/// Every mapping an instrument has, enabled or not, in precedence order.
///
/// `effective_prices::enabled_price_sources` deliberately drops disabled rows
/// because valuation must never read behind them; the status endpoint needs the
/// full list so the UI can say a source exists but is switched off.
async fn all_price_sources(
    pool: &SqlitePool,
    instrument_id: i64,
) -> Result<Vec<PriceSourceStatus>, MarketDataError> {
    let mut sources = Vec::new();
    for provider in PRICE_PROVIDER_PRECEDENCE {
        let mapping =
            provider_symbols::find_by_instrument_provider(pool, instrument_id, *provider).await?;
        if let Some(mapping) = mapping {
            sources.push(PriceSourceStatus {
                provider: mapping.provider.to_string(),
                provider_symbol: mapping.provider_symbol,
                asset_class: mapping.asset_class,
                currency: mapping.currency,
                enabled: mapping.enabled,
            });
        }
    }
    Ok(sources)
}

/// Resolve the latest close across every enabled source, so `/api/prices/status`
/// agrees with what valuation actually used.
///
/// `Unmapped` now means "no enabled source at all", not "the Yahoo mapping is
/// off": a disabled mapping alongside an enabled one reports the resolved price.
async fn latest_price_snapshot(
    pool: &SqlitePool,
    instrument: &instruments::InstrumentRow,
    sources: &[PriceSourceMapping],
    as_of_date: NaiveDate,
) -> Result<PriceSnapshotState, MarketDataError> {
    if subunit_of(&instrument.currency).is_some() {
        return Ok(PriceSnapshotState::missing("price_in_subunit_currency"));
    }
    if sources.is_empty() {
        return Ok(PriceSnapshotState::unmapped());
    }

    let candidate =
        effective_prices::effective_latest_on_or_before(pool, instrument.id, as_of_date).await?;
    let Some(candidate) = candidate else {
        let reason = if sources.iter().any(PriceSourceMapping::has_subunit_currency) {
            "price_in_subunit_currency"
        } else {
            "missing_price"
        };
        return Ok(PriceSnapshotState::missing(reason));
    };

    let provider = candidate.source.as_str().to_owned();
    let provider_symbol = sources
        .iter()
        .find(|source| source.provider.as_str() == provider)
        .map(|source| source.provider_symbol.clone())
        .unwrap_or_default();

    Ok(PriceSnapshotState::available(
        candidate.date.format("%Y-%m-%d").to_string(),
        candidate.close.to_string(),
        provider,
        provider_symbol,
    ))
}

async fn latest_fx_snapshot(
    pool: &SqlitePool,
    currency: &str,
    as_of_date: NaiveDate,
) -> Result<PriceSnapshotState, MarketDataError> {
    if currency.eq_ignore_ascii_case(SEK) {
        return Ok(PriceSnapshotState::available(
            as_of_date.format("%Y-%m-%d").to_string(),
            Decimal::ONE.to_string(),
            "identity".to_owned(),
            format!("{SEK}/{SEK}"),
        ));
    }

    let row = fx_rates::find_latest_on_or_before(pool, currency, SEK, BASE_FX_PROVIDER, as_of_date)
        .await?;
    Ok(match row {
        Some(row) => PriceSnapshotState::available(
            row.date,
            row.rate,
            row.provider.to_string(),
            format!("{}/{}", row.base, row.quote),
        ),
        None => PriceSnapshotState::missing("missing_fx"),
    })
}

#[cfg(test)]
mod tests {
    use super::super::refresh::tests::{
        buy, empty_search, instrument, map_nasdaq_symbol, map_yahoo_symbol, multi_provider_service,
        set_conviction, silent_fake_price, test_state,
    };
    use crate::{
        api::test_support::holdings_by_symbol,
        clock::Clock,
        db::{self, prices, provider_symbols},
        import::now_iso8601,
        market_data::SnapshotStatus,
        providers::{FakeFxRateProvider, FakePriceProvider, FxProvider, MarketDataProvider},
        state::AppState,
    };
    use rust_decimal_macros::dec;

    #[tokio::test]
    async fn price_status_names_the_subunit_reason() {
        let (pool, service) = test_state(FakePriceProvider::new(), FakeFxRateProvider::new()).await;
        let id = instrument(&pool, "ZZRELAY", "XLON", "GBP").await;
        provider_symbols::upsert(
            &pool,
            &provider_symbols::NewProviderSymbol {
                instrument_id: id,
                provider: MarketDataProvider::Yahoo,
                provider_symbol: "ZZRELAY.L".to_owned(),
                asset_class: None,
                currency: Some("GBp".to_owned()),
                enabled: true,
                created_at: now_iso8601(),
                updated_at: now_iso8601(),
            },
        )
        .await
        .unwrap();

        let clock = Clock::fixed("2026-04-30".parse().unwrap());
        let status = service.status(&pool, &clock).await.unwrap();
        let latest = &status.instruments[0].latest_price;
        assert!(matches!(latest.status, SnapshotStatus::Missing));
        assert_eq!(latest.reason.as_deref(), Some("price_in_subunit_currency"));
    }

    #[tokio::test]
    async fn unmapped_instrument_in_a_subunit_currency_names_its_reason() {
        let (pool, service) = test_state(FakePriceProvider::new(), FakeFxRateProvider::new()).await;
        let id = instrument(&pool, "ZZRELAY", "XLON", "GBp").await;
        buy(&pool, id, "2026-04-01", 1, "100", "GBp", Some("0.1")).await;
        let clock = Clock::fixed("2026-04-30".parse().unwrap());
        let state = AppState::with_market_data(pool, service).with_clock(clock);

        let status = state
            .market_data
            .status(&state.pool, &state.clock)
            .await
            .unwrap();
        let latest = serde_json::to_value(&status.instruments[0].latest_price).unwrap();
        let holdings = holdings_by_symbol(&state).await;
        let value = &holdings["ZZRELAY"]["valuation"]["market_value_base"];
        assert_eq!(
            (
                value["status"].as_str(),
                latest["status"].as_str(),
                latest["reason"].as_str()
            ),
            (
                Some("unavailable"),
                Some("missing"),
                Some("price_in_subunit_currency")
            )
        );
        assert!(
            value["reasons"].as_array().is_some_and(|reasons| {
                reasons
                    .iter()
                    .any(|reason| reason == "price_in_subunit_currency")
            }),
            "{value}"
        );
    }

    #[tokio::test]
    async fn status_readiness_includes_convicted_never_traded_instrument() {
        let price_provider = FakePriceProvider::with_provider(MarketDataProvider::Yahoo);
        let fx_provider = FakeFxRateProvider::with_provider(FxProvider::Frankfurter);

        let (pool, service) = test_state(price_provider, fx_provider).await;
        let watch = instrument(&pool, "WATCH", "NASDAQ", "SEK").await;
        map_yahoo_symbol(&pool, watch, "WATCH", true).await;
        set_conviction(&pool, watch, "MEDIUM").await;

        let status = service
            .status(&pool, &crate::clock::Clock::System)
            .await
            .expect("status should succeed");
        assert_eq!(status.instruments.len(), 1);
        assert_eq!(status.instruments[0].symbol, "WATCH");
        assert_eq!(status.instruments[0].open_quantity, 0);
        let sources = &status.instruments[0].price_sources;
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].provider, "YAHOO");
        assert_eq!(sources[0].provider_symbol, "WATCH");
        assert!(sources[0].enabled);
    }

    #[tokio::test]
    async fn price_status_lists_every_source_and_names_the_effective_one() {
        let service = multi_provider_service(
            silent_fake_price(),
            empty_search(MarketDataProvider::Yahoo),
            FakePriceProvider::with_provider(MarketDataProvider::NasdaqNordic),
            empty_search(MarketDataProvider::NasdaqNordic),
            FakeFxRateProvider::with_provider(FxProvider::Frankfurter),
        );
        let pool = db::memory_pool().await.expect("memory pool");
        let azn = instrument(&pool, "AZN", "STO", "SEK").await;
        buy(&pool, azn, "2026-06-01", 10, "1300", "SEK", None).await;
        map_yahoo_symbol(&pool, azn, "AZN.L", false).await;
        map_nasdaq_symbol(&pool, azn, "TX271", "SHARES", "SEK", true).await;
        prices::upsert(
            &pool,
            &prices::NewPrice {
                instrument_id: azn,
                provider: MarketDataProvider::NasdaqNordic,
                provider_symbol: "TX271".to_owned(),
                date: crate::clock::Clock::System.today(),
                close: dec!(1369.00),
                currency: "SEK".to_owned(),
                fetched_at: now_iso8601(),
            },
        )
        .await
        .expect("nasdaq row should insert");

        let status = service
            .status(&pool, &crate::clock::Clock::System)
            .await
            .expect("status should succeed");
        let entry = &status.instruments[0];

        assert_eq!(entry.price_sources.len(), 2);
        assert_eq!(entry.price_sources[0].provider, "YAHOO");
        assert!(!entry.price_sources[0].enabled);
        assert_eq!(entry.price_sources[1].provider, "NASDAQ_NORDIC");
        assert_eq!(
            entry.price_sources[1].asset_class.as_deref(),
            Some("SHARES")
        );
        assert!(entry.price_sources[1].enabled);

        assert_eq!(
            entry.effective_price_source.as_deref(),
            Some("NASDAQ_NORDIC")
        );
        assert!(matches!(
            entry.latest_price.status,
            SnapshotStatus::Available
        ));
    }
}
