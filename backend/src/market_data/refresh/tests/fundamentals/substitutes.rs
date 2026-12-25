//! The refresh after Yahoo withdrew total revenue, diluted EPS, diluted shares and
//! market value: recorded public answers, invented prices and rates.
use super::*;
use crate::providers::yahoo_fundamentals::{YahooFundamentalsClient, REQUEST_SET};

const NOON: &str = "2026-12-01T12:00:00Z";

fn today() -> NaiveDate {
    "2026-12-25".parse().unwrap()
}
fn quarter_end() -> NaiveDate {
    "2026-09-30".parse().unwrap()
}
fn answer(symbol: &str) -> Vec<FundamentalValue> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fundamentals")
        .join(format!("yahoo_timeseries_withdrawn_{symbol}.json"));
    YahooFundamentalsClient::parse_response(&std::fs::read_to_string(path).unwrap()).unwrap()
}
async fn stored_link(pool: &SqlitePool, id: i64, answered_request_set: i64, days_ago: i64) {
    store(pool, id, "TEST", "EUR").await;
    let at = format!("{}T12:00:00Z", today() - chrono::Duration::days(days_ago));
    sqlx::query("UPDATE instrument_fundamentals_sources SET answered_request_set=?, last_attempt_at=?, last_success_at=? WHERE instrument_id=?")
        .bind(answered_request_set).bind(&at).bind(&at).bind(id).execute(pool).await.unwrap();
}
async fn run(
    pool: &SqlitePool,
    day: NaiveDate,
    fx: &FakeFxRateProvider,
    figures: &FakeFundamentalsProvider,
) -> crate::market_data::RefreshPricesResponse {
    let prices = FakePriceProvider::new();
    prices.push_response(Ok(vec![DailyClose {
        provider: MarketDataProvider::Yahoo,
        provider_symbol: "TEST".into(),
        date: day,
        close: dec!(100),
        currency: "SEK".into(),
    }]));
    MarketDataService::with_provider_registry(registry(prices, fx.clone(), figures.clone()))
        .refresh(pool, &Clock::fixed(day), RefreshTrigger::Manual, request())
        .await
        .unwrap()
}
fn figures_item(
    result: &crate::market_data::RefreshPricesResponse,
) -> &crate::market_data::fundamentals_refresh::FundamentalsItem {
    result
        .fundamentals
        .items
        .iter()
        .find(|i| i.fx_pair.is_none())
        .unwrap()
}
fn rate(base: &str, date: NaiveDate) -> FxRate {
    FxRate {
        provider: FxProvider::Frankfurter,
        base: base.into(),
        quote: "SEK".into(),
        date,
        rate: dec!(11),
    }
}
async fn close_at_quarter_end(pool: &SqlitePool, id: i64) {
    crate::db::prices::upsert(
        pool,
        &crate::db::prices::NewPrice {
            instrument_id: id,
            provider: MarketDataProvider::Yahoo,
            provider_symbol: "TEST".into(),
            date: quarter_end(),
            close: dec!(2000),
            currency: "SEK".into(),
            fetched_at: NOON.into(),
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn an_old_request_set_is_asked_once_and_the_new_inputs_join_the_old_ones() {
    let pool = db::testing::memory_pool().await;
    let id = target(&pool, "TEST").await;
    stored_link(&pool, id, 0, 1).await;
    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(answer("sap")));
    figures.push_listing(Ok(listing()));
    let fx = FakeFxRateProvider::new();
    fx.push_response(Ok(vec![rate("EUR", today())]));
    fx.push_response(Ok(vec![rate("EUR", quarter_end())]));
    let result = run(&pool, today(), &fx, &figures).await;
    // The withdrawn series alone never make an answer incomplete.
    assert_eq!(result.fundamentals.status, FundamentalsStatus::Succeeded);
    assert!(figures_item(&result).missing_inputs.is_empty());
    let stored = fundamental_values::active_values(&pool, id).await.unwrap();
    let find = |metric, period| {
        stored
            .iter()
            .find(|v| {
                v.input.metric == metric
                    && v.input.period_type == period
                    && v.input.period_end == quarter_end()
            })
            .map(|v| v.input.value)
    };
    // The old total revenue survives beside the operating revenue.
    assert_eq!(find(Metric::Revenue, PeriodType::Quarter), Some(dec!(100)));
    assert_eq!(
        find(Metric::OperatingRevenue, PeriodType::Quarter),
        Some(dec!(10270000000))
    );
    assert_eq!(
        find(Metric::PriceToBook, PeriodType::Evidence),
        Some(dec!(4.709901))
    );
    assert_eq!(
        fundamental_values::report_currencies(&pool, id)
            .await
            .unwrap(),
        std::collections::BTreeSet::from(["EUR".to_owned()])
    );
    // Neither today nor tomorrow asks again.
    run(&pool, today(), &FakeFxRateProvider::new(), &figures).await;
    let tomorrow = today() + chrono::Duration::days(1);
    let next = run(&pool, tomorrow, &FakeFxRateProvider::new(), &figures).await;
    assert_eq!(figures_item(&next).reason.as_deref(), Some("not_due"));
    assert_eq!(figures.calls().len(), 1);
}

#[tokio::test]
async fn any_answer_ends_the_upgrade_request_but_an_outage_does_not() {
    for (response, asked_tomorrow) in [
        // No new series at all, and no quarters at all, are both answers.
        (Ok(vec![value("EUR")]), false),
        (Ok(vec![]), false),
        (
            Err(ProviderError::provider_error("YAHOO", "bad payload")),
            false,
        ),
        (Err(ProviderError::transport("YAHOO", "offline")), true),
        (
            Err(ProviderError::with_http_status("YAHOO", 429, "slow down")),
            true,
        ),
    ] {
        let pool = db::testing::memory_pool().await;
        let id = target(&pool, "TEST").await;
        stored_link(&pool, id, 0, 1).await;
        let figures = FakeFundamentalsProvider::new();
        figures.push_response(response);
        figures.push_listing(Ok(listing()));
        run(&pool, today(), &FakeFxRateProvider::new(), &figures).await;
        assert_eq!(figures.calls().len(), 1);
        run(
            &pool,
            today() + chrono::Duration::days(1),
            &FakeFxRateProvider::new(),
            &figures,
        )
        .await;
        assert_eq!(figures.calls().len(), 1 + usize::from(asked_tomorrow));
    }
}

#[tokio::test]
async fn an_incomplete_answer_is_partial_after_dates_and_rates_are_merged() {
    let pool = db::testing::memory_pool().await;
    let id = target(&pool, "TEST").await;
    stored_link(&pool, id, 0, 1).await;
    let mut values = answer("sap");
    values.retain(|v| {
        !(matches!(
            v.metric,
            Metric::OperatingRevenue | Metric::OrdinaryShares | Metric::PriceToBook
        ) && v.period_end == quarter_end())
    });
    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(values));
    figures.push_listing(Ok(listing()));
    let fx = FakeFxRateProvider::new();
    fx.push_response(Ok(vec![rate("EUR", today())]));
    let result = run(&pool, today(), &fx, &figures).await;
    let item = figures_item(&result);
    assert_eq!(item.status, FundamentalsItemStatus::Fetched);
    assert_eq!(item.reason.as_deref(), Some("figures_incomplete"));
    assert_eq!(
        item.missing_inputs,
        ["revenue", "share_count", "share_unit"]
    );
    assert_eq!(result.fundamentals.status, FundamentalsStatus::Partial);
    assert_eq!(
        (result.fundamentals.fetched, result.fundamentals.failed),
        (1, 0)
    );
    // The price refresh itself is unaffected, and nothing is retried tomorrow.
    assert_eq!(result.status, RefreshRunStatus::Succeeded);
    let link = fundamentals_sources::find(&pool, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        link.last_attempt_reason.as_deref(),
        Some("figures_incomplete")
    );
    assert_eq!(link.last_attempt_status, Some(AttemptStatus::Succeeded));
    let tomorrow = today() + chrono::Duration::days(1);
    run(&pool, tomorrow, &FakeFxRateProvider::new(), &figures).await;
    assert_eq!(figures.calls().len(), 1);
}

#[tokio::test]
async fn a_missing_quarter_end_rate_is_requested_once_from_an_empty_history() {
    let pool = db::testing::memory_pool().await;
    let id = target(&pool, "TEST").await;
    stored_link(&pool, id, 0, 1).await;
    close_at_quarter_end(&pool, id).await;
    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(answer("sap")));
    figures.push_listing(Ok(listing()));
    let fx = FakeFxRateProvider::new();
    fx.push_response(Ok(vec![rate("EUR", today())]));
    fx.push_response(Ok(vec![rate("EUR", quarter_end())]));
    run(&pool, today(), &fx, &figures).await;
    let calls = fx.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[1].base, "EUR");
    assert_eq!(calls[1].start, "2026-09-21".parse::<NaiveDate>().unwrap());
    assert_eq!(calls[1].end, quarter_end());
    let again = FakeFxRateProvider::new();
    again.push_response(Ok(vec![rate("EUR", today())]));
    run(&pool, today(), &again, &figures).await;
    assert_eq!(again.calls().len(), 1, "the stored rate is enough");
}

#[tokio::test]
async fn a_failed_quarter_end_request_waits_until_tomorrow() {
    let pool = db::testing::memory_pool().await;
    let id = target(&pool, "TEST").await;
    stored_link(&pool, id, 0, 1).await;
    close_at_quarter_end(&pool, id).await;
    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(answer("sap")));
    figures.push_listing(Ok(listing()));
    for (day, expected_calls) in [
        (today(), 2),
        (today(), 1),
        (today() + chrono::Duration::days(1), 2),
    ] {
        let fx = FakeFxRateProvider::new();
        fx.push_response(Ok(vec![rate("EUR", day)]));
        fx.push_response(Err(ProviderError::transport("FRANKFURTER", "offline")));
        run(&pool, day, &fx, &figures).await;
        assert_eq!(fx.calls().len(), expected_calls);
    }
}

#[test]
fn every_recorded_answer_is_complete_and_old_answers_stay_complete() {
    use crate::domain::company_figures::missing_inputs;
    for symbol in ["msft", "sap", "baba", "tm", "jpm"] {
        assert!(
            missing_inputs(&answer(symbol), today()).is_empty(),
            "{symbol}"
        );
    }
    let old = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/fundamentals/yahoo_timeseries_msft.json"),
    )
    .unwrap();
    let old = YahooFundamentalsClient::parse_response(&old).unwrap();
    let recorded_on = old
        .iter()
        .filter(|v| v.metric == Metric::MarketCap)
        .map(|v| v.period_end)
        .max()
        .unwrap();
    assert!(missing_inputs(&old, recorded_on).is_empty());
    // Negative equity is an answer, not a gap.
    let mut negative = answer("msft");
    for v in &mut negative {
        if v.metric == Metric::CommonEquity {
            v.value = -v.value;
        }
    }
    assert!(missing_inputs(&negative, today()).is_empty());
    negative.retain(|v| v.metric != Metric::CommonEquity);
    assert_eq!(missing_inputs(&negative, today()), ["share_unit"]);
    assert_eq!(REQUEST_SET, 1);
}

#[test]
fn revenue_counts_as_sent_when_the_year_supplies_it_and_not_when_currencies_differ() {
    use crate::domain::company_figures::missing_inputs;
    let mut values = answer("msft");
    let quarters: Vec<_> = values
        .iter()
        .filter(|v| v.metric == Metric::OperatingRevenue && v.period_type == PeriodType::Quarter)
        .map(|v| (v.period_end, v.value))
        .collect();
    let mut annual = values
        .iter()
        .find(|v| v.metric == Metric::OperatingRevenue && v.period_end == quarter_end())
        .unwrap()
        .clone();
    annual.period_type = PeriodType::Annual;
    annual.value = quarters.iter().rev().take(4).map(|(_, value)| *value).sum();
    let mut eps = annual.clone();
    values.retain(|v| v.metric != Metric::OperatingRevenue || v.period_end != quarter_end());
    assert_eq!(missing_inputs(&values, today()), ["revenue"]);
    let mut reconstructed = values.clone();
    reconstructed.push(annual);
    assert!(missing_inputs(&reconstructed, today()).is_empty());
    // Two currencies for the quarter say nothing about whether revenue was sent.
    eps.period_type = PeriodType::Quarter;
    eps.metric = Metric::DilutedEps;
    eps.currency = Some("EUR".into());
    values.push(eps);
    assert_eq!(missing_inputs(&values, today()), ["revenue"]);
}

#[tokio::test]
async fn a_new_holding_gets_the_quarter_end_rate_before_its_older_prices_arrive() {
    let pool = db::testing::memory_pool().await;
    target(&pool, "TEST").await;
    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(answer("sap")));
    figures.push_listing(Ok(listing()));
    let fx = FakeFxRateProvider::new();
    fx.push_response(Ok(vec![rate("EUR", today())]));
    fx.push_response(Ok(vec![rate("EUR", quarter_end())]));
    run(&pool, today(), &fx, &figures).await;
    let calls = fx.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(
        (calls[1].base.as_str(), calls[1].end),
        ("EUR", quarter_end())
    );
}

#[tokio::test]
async fn an_interrupted_request_counts_for_its_day_and_is_made_again_the_next() {
    let pool = db::testing::memory_pool().await;
    let id = target(&pool, "TEST").await;
    stored_link(&pool, id, 0, 1).await;
    let link = fundamentals_sources::find(&pool, id)
        .await
        .unwrap()
        .unwrap();
    let at = Clock::fixed(today()).now_utc().to_rfc3339();
    let mut conn = pool.acquire().await.unwrap();
    fundamental_values::reserve_attempt(&mut conn, id, Some(&link.token), &at)
        .await
        .unwrap();
    drop(conn);
    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(answer("msft")));
    figures.push_listing(Ok(listing()));
    run(&pool, today(), &FakeFxRateProvider::new(), &figures).await;
    assert_eq!(figures.calls().len(), 0);
    let tomorrow = today() + chrono::Duration::days(1);
    run(&pool, tomorrow, &FakeFxRateProvider::new(), &figures).await;
    assert_eq!(figures.calls().len(), 1);
}
