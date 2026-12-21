use super::{
    lease_coordination::{close_file_pools, two_file_pools},
    *,
};
use crate::{
    domain::{fundamentals::FundamentalValue, market_index::MARKET_INDEXES},
    providers::{
        yahoo_fundamentals::{FundamentalsRequest, ListingDetails},
        FakeFundamentalsProvider, FundamentalsProvider, PriceHistory, PriceHistoryRequest,
        ProviderResult,
    },
    state::AppState,
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use serde_json::{json, Value};
use std::{fmt::Debug, future::Future, pin::Pin, time::Duration as StdDuration};
use tokio::sync::Notify;
use tower::ServiceExt;

#[derive(Clone, Default)]
struct Gate(Arc<GateState>);

#[derive(Default)]
struct GateState {
    used: AtomicBool,
    entered: Notify,
    release: Notify,
}

impl Gate {
    async fn pause_first_call(&self) {
        if !self.0.used.swap(true, Ordering::Relaxed) {
            self.0.entered.notify_one();
            self.0.release.notified().await;
        }
    }

    async fn wait_for(&self, refresh: Pin<&mut impl Future<Output = impl Debug>>) {
        tokio::select! {
            () = self.0.entered.notified() => {}
            result = refresh => panic!("refresh finished before reaching its provider gate: {result:?}"),
        }
    }

    fn release(&self) {
        self.0.release.notify_one();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    SymbolMatching,
    Prices,
    ExchangeRates,
    CompanyFigures,
    PriceHistory,
    MarketIndexes,
}

struct Gated<P> {
    fake: P,
    gates: Vec<(Pass, Gate)>,
}

impl<P> Gated<P> {
    fn new(fake: P, gates: &[(Pass, Gate)]) -> Self {
        Self {
            fake,
            gates: gates.to_vec(),
        }
    }

    async fn pause_at(&self, pass: Pass) {
        if let Some((_, gate)) = self.gates.iter().find(|(candidate, _)| *candidate == pass) {
            gate.pause_first_call().await;
        }
    }
}

#[async_trait::async_trait]
impl PriceProvider for Gated<FakePriceProvider> {
    async fn daily_history(&self, request: &PriceHistoryRequest) -> ProviderResult<PriceHistory> {
        let pass = if MARKET_INDEXES
            .iter()
            .any(|index| index.provider_symbol == request.symbol)
        {
            Pass::MarketIndexes
        } else if request.start == day() - Duration::days(365 + 30) {
            Pass::PriceHistory
        } else {
            Pass::Prices
        };
        self.pause_at(pass).await;
        self.fake.daily_history(request).await
    }
}

#[async_trait::async_trait]
impl FxRateProvider for Gated<FakeFxRateProvider> {
    async fn fx_history(
        &self,
        base: &str,
        quote: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> ProviderResult<Vec<FxRate>> {
        self.pause_at(Pass::ExchangeRates).await;
        self.fake.fx_history(base, quote, start, end).await
    }
}

#[async_trait::async_trait]
impl SymbolSearchProvider for Gated<FakeSymbolSearchProvider> {
    async fn search(&self, query: &str) -> ProviderResult<Vec<SymbolSearchMatch>> {
        self.pause_at(Pass::SymbolMatching).await;
        self.fake.search(query).await
    }
}

#[async_trait::async_trait]
impl FundamentalsProvider for Gated<FakeFundamentalsProvider> {
    async fn fetch(&self, request: &FundamentalsRequest) -> ProviderResult<Vec<FundamentalValue>> {
        self.pause_at(Pass::CompanyFigures).await;
        self.fake.fetch(request).await
    }

    async fn listing(&self, request: &FundamentalsRequest) -> ProviderResult<ListingDetails> {
        self.fake.listing(request).await
    }
}

fn day() -> NaiveDate {
    "2026-11-11".parse().expect("valuation date")
}

async fn holding(pool: &SqlitePool, currency: &str) {
    let (symbol, exchange) = if currency == "USD" {
        ("TALLYTEST", "NASDAQ")
    } else {
        ("TALLYTEST.ST", "XSTO")
    };
    let id = instrument(pool, symbol, exchange, currency).await;
    buy(pool, id, "2025-01-01", 1, "100", currency, Some("10")).await;
    if currency == "SEK" {
        map_yahoo_symbol(pool, id, symbol, true).await;
    }
}

fn registry(gates: &[(Pass, Gate)], currency: &str) -> ProviderRegistry {
    let prices = silent_fake_price();
    let close = DailyClose {
        provider: MarketDataProvider::Yahoo,
        provider_symbol: if currency == "USD" {
            "TALLYTEST"
        } else {
            "TALLYTEST.ST"
        }
        .into(),
        date: day(),
        close: dec!(100),
        currency: currency.into(),
    };
    // The single close makes the held listing's local series short enough for top-up.
    prices.push_response(Ok(vec![close.clone()]));
    prices.push_response(Ok(vec![close]));
    prices.push_response(Ok(vec![]));

    let fx = FakeFxRateProvider::with_provider(FxProvider::Frankfurter);
    fx.push_response(Ok(vec![FxRate {
        provider: FxProvider::Frankfurter,
        base: "USD".into(),
        quote: "SEK".into(),
        date: day(),
        rate: dec!(10),
    }]));

    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(vec![]));
    figures.push_listing(Ok(ListingDetails {
        security_type: Some("EQUITY".into()),
        splits: vec![],
    }));

    ProviderRegistry::new()
        .with_price_provider(MarketDataProvider::Yahoo, Gated::new(prices, gates))
        .with_fx_provider(Gated::new(fx, gates))
        .with_fundamentals_provider(Gated::new(figures, gates))
        .with_symbol_search_provider(
            MarketDataProvider::Yahoo,
            Gated::new(empty_search(MarketDataProvider::Yahoo), gates),
        )
}

async fn fixture(pass: Pass, gates: &[(Pass, Gate)]) -> AppState {
    let pool = db::testing::memory_pool().await;
    let currency = if pass == Pass::ExchangeRates {
        "USD"
    } else {
        "SEK"
    };
    if pass == Pass::SymbolMatching {
        instrument_with_isin(&pool, "TALLYTEST", "AVANZA", currency, "US0000000001").await;
    } else {
        holding(&pool, currency).await;
    }
    let service = MarketDataService::with_provider_registry(registry(gates, currency));
    AppState::with_market_data(pool, service).with_clock(Clock::fixed(day()))
}

async fn request_json(state: &AppState, request: Request<Body>) -> Value {
    let response = crate::api::router(state.clone())
        .oneshot(request)
        .await
        .expect("request completes");
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body");
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    serde_json::from_slice(&body).expect("JSON response")
}

async fn data_version(state: &AppState) -> Value {
    let request = Request::get("/api/data-version")
        .body(Body::empty())
        .expect("version request");
    request_json(state, request).await
}

async fn post_refresh(state: &AppState, body: Value) -> Value {
    let request = Request::post("/api/prices/refresh")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("refresh request");
    request_json(state, request).await
}

async fn latest_refresh(state: &AppState, trigger: RefreshTrigger) -> RefreshPricesResponse {
    state
        .market_data
        .refresh(
            &state.pool,
            &state.clock,
            trigger,
            RefreshPricesRequest {
                mode: RefreshMode::Latest,
                start_date: None,
                end_date: None,
            },
        )
        .await
        .expect("latest refresh completes")
}

async fn snapshot_at_gate(
    state: &AppState,
    gate: &Gate,
    refresh: impl Future<Output = impl Debug>,
) -> Value {
    let mut refresh = std::pin::pin!(refresh);
    gate.wait_for(refresh.as_mut()).await;
    let snapshot = data_version(state).await;
    gate.release();
    refresh.await;
    snapshot
}

fn assert_step(body: &Value, mode: RefreshMode, index: usize, published: bool) {
    let progress = &body["refresh_progress"];
    assert!(
        progress.is_object(),
        "refresh_progress should report step {index}, got {progress}"
    );
    let mut steps = vec![
        json!({"id": "symbol_matching", "label": "Matching price sources"}),
        json!({"id": "prices", "label": "Prices"}),
        json!({"id": "exchange_rates", "label": "Exchange rates"}),
    ];
    if mode == RefreshMode::Latest {
        steps.extend([
            json!({"id": "company_figures", "label": "Company figures"}),
            json!({"id": "price_history", "label": "Price history"}),
            json!({"id": "market_indexes", "label": "Market indexes"}),
        ]);
    }
    assert_eq!(progress["stage"], "step");
    assert_eq!(progress["steps"], Value::Array(steps));
    assert_eq!(progress["step_index"], index);
    assert_eq!(progress["prices_published"], published);
    assert_eq!(progress.get("total"), Some(&Value::Null));
}

#[tokio::test]
#[ignore = "red: `refresh_progress` is null."]
async fn progress_names_each_pass_while_it_calls_its_provider() {
    let mut snapshots = Vec::new();
    for pass in [
        Pass::SymbolMatching,
        Pass::Prices,
        Pass::ExchangeRates,
        Pass::CompanyFigures,
        Pass::PriceHistory,
        Pass::MarketIndexes,
    ] {
        let gate = Gate::default();
        let state = fixture(pass, &[(pass, gate.clone())]).await;
        let snapshot = snapshot_at_gate(
            &state,
            &gate,
            post_refresh(&state, json!({"mode": "latest"})),
        )
        .await;
        assert_eq!(snapshot["prices_refreshing"], true, "{pass:?}");
        snapshots.push(snapshot);
    }
    for (index, snapshot) in snapshots.iter().enumerate() {
        assert_step(snapshot, RefreshMode::Latest, index, index >= 3);
    }
}

#[tokio::test]
#[ignore = "red: Null."]
async fn backfill_progress_lists_only_its_three_steps() {
    let gate = Gate::default();
    let state = fixture(Pass::Prices, &[(Pass::Prices, gate.clone())]).await;
    let body = snapshot_at_gate(
        &state,
        &gate,
        post_refresh(
            &state,
            json!({"mode": "backfill", "start_date": "2026-11-01"}),
        ),
    )
    .await;

    assert_eq!(body["prices_refreshing"], true);
    assert_step(&body, RefreshMode::Backfill, 1, false);
}

#[tokio::test]
#[ignore = "red: Null."]
async fn progress_says_prices_are_published_once_the_revision_is_bumped() {
    let prices = Gate::default();
    let figures = Gate::default();
    let state = fixture(
        Pass::CompanyFigures,
        &[
            (Pass::Prices, prices.clone()),
            (Pass::CompanyFigures, figures.clone()),
        ],
    )
    .await;
    let before = data_version(&state).await;
    let mut run = std::pin::pin!(post_refresh(&state, json!({"mode": "latest"})));
    prices.wait_for(run.as_mut()).await;
    let during_prices = data_version(&state).await;
    prices.release();
    figures.wait_for(run.as_mut()).await;
    let during_figures = data_version(&state).await;
    figures.release();
    run.await;

    assert_eq!(during_prices["prices_refreshing"], true);
    assert_eq!(during_figures["prices_refreshing"], true);
    assert_eq!(during_prices["data_revision"], before["data_revision"]);
    assert_ne!(
        during_figures["data_revision"],
        during_prices["data_revision"]
    );
    assert_step(&during_prices, RefreshMode::Latest, 1, false);
    assert_step(&during_figures, RefreshMode::Latest, 3, true);
}

#[tokio::test]
#[ignore = "red: Null."]
async fn launch_refresh_reports_progress_like_a_manual_refresh() {
    let launch_gate = Gate::default();
    let launch = fixture(Pass::Prices, &[(Pass::Prices, launch_gate.clone())]).await;
    let launch_body = snapshot_at_gate(
        &launch,
        &launch_gate,
        latest_refresh(&launch, RefreshTrigger::Launch),
    )
    .await;
    let manual_gate = Gate::default();
    let manual = fixture(Pass::Prices, &[(Pass::Prices, manual_gate.clone())]).await;
    let manual_body = snapshot_at_gate(
        &manual,
        &manual_gate,
        post_refresh(&manual, json!({"mode": "latest"})),
    )
    .await;

    assert_eq!(launch_body["prices_refreshing"], true);
    assert_eq!(manual_body["prices_refreshing"], true);
    assert_step(&launch_body, RefreshMode::Latest, 1, false);
    assert_step(&manual_body, RefreshMode::Latest, 1, false);
}

#[tokio::test]
#[ignore = "red: Null."]
async fn a_second_refresh_request_does_not_reset_progress() {
    let gate = Gate::default();
    let state = fixture(Pass::Prices, &[(Pass::Prices, gate.clone())]).await;
    let mut first = std::pin::pin!(post_refresh(&state, json!({"mode": "latest"})));
    gate.wait_for(first.as_mut()).await;
    let before_second = data_version(&state).await;
    let second = post_refresh(&state, json!({"mode": "latest"})).await;
    let after_second = data_version(&state).await;
    gate.release();
    let first = first.await;

    assert_eq!(second["status"], "running");
    assert_eq!(second["run_id"], first["run_id"]);
    assert_eq!(before_second["prices_refreshing"], true);
    assert_eq!(after_second["prices_refreshing"], true);
    assert_step(&after_second, RefreshMode::Latest, 1, false);
    assert_step(&before_second, RefreshMode::Latest, 1, false);
}

fn leased_state(
    pool: &SqlitePool,
    owner: &str,
    stale_after: StdDuration,
    clock: Clock,
    gates: &[(Pass, Gate)],
) -> AppState {
    let service = MarketDataService::with_provider_registry_and_lease(
        registry(gates, "SEK"),
        owner.into(),
        stale_after,
        REFRESH_HEARTBEAT_INTERVAL,
    );
    AppState::with_market_data(pool.clone(), service).with_clock(clock)
}

#[tokio::test]
#[ignore = "red: A's progress is null."]
async fn another_process_running_the_refresh_shows_refreshing_without_progress() {
    let (first_pool, second_pool, path) = two_file_pools("progress-foreign-claim").await;
    holding(&first_pool, "SEK").await;
    let gate = Gate::default();
    let clock = Clock::fixed(day());
    let stale_after = StdDuration::from_secs(120);
    let first = leased_state(
        &first_pool,
        "owner-a",
        stale_after,
        clock.clone(),
        &[(Pass::Prices, gate.clone())],
    );
    let second = leased_state(&second_pool, "owner-b", stale_after, clock, &[]);
    let mut run = std::pin::pin!(latest_refresh(&first, RefreshTrigger::Manual));
    gate.wait_for(run.as_mut()).await;
    let first_body = data_version(&first).await;
    let second_body = data_version(&second).await;
    gate.release();
    run.await;
    close_file_pools(first_pool, second_pool, path).await;

    assert_eq!(first_body["prices_refreshing"], true);
    assert_eq!(second_body["prices_refreshing"], true);
    assert_step(&first_body, RefreshMode::Latest, 1, false);
    assert_eq!(second_body.get("refresh_progress"), Some(&Value::Null));
}

#[test]
#[ignore = "red: B's progress is null."]
fn a_lost_lease_never_shows_the_old_runs_progress() {
    // A's runtime stays parked during takeover so its heartbeat cannot clear its old
    // progress before the endpoint has to reject it against B's live claim.
    let runtime_a = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let runtime_b = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (first_pool, second_pool, path) = runtime_b.block_on(async {
        let pools = two_file_pools("progress-lease-lost").await;
        holding(&pools.0, "SEK").await;
        pools
    });
    let start = "2026-11-11T12:00:00Z".parse().expect("claim time");
    let first_clock = Clock::fixed_instant(start);
    let second_clock = Clock::fixed_instant(start + Duration::seconds(10));
    let first_gate = Gate::default();
    let second_gate = Gate::default();
    // The contender uses its own staleness threshold when deciding to take over.
    let stale_after = StdDuration::from_secs(1);
    let first = leased_state(
        &first_pool,
        "owner-a",
        stale_after,
        first_clock.clone(),
        &[(Pass::Prices, first_gate.clone())],
    );
    let second = leased_state(
        &second_pool,
        "owner-b",
        stale_after,
        second_clock.clone(),
        &[(Pass::Prices, second_gate.clone())],
    );
    let mut first_run = std::pin::pin!(latest_refresh(&first, RefreshTrigger::Manual));
    runtime_a.block_on(first_gate.wait_for(first_run.as_mut()));

    let mut second_run = std::pin::pin!(latest_refresh(&second, RefreshTrigger::Manual));
    let (first_body, second_body) = runtime_b.block_on(async {
        second_gate.wait_for(second_run.as_mut()).await;
        first_clock.set_instant(second_clock.now_utc());
        (data_version(&first).await, data_version(&second).await)
    });

    first_gate.release();
    let first_result = runtime_a.block_on(first_run);
    second_gate.release();
    let second_result = runtime_b.block_on(second_run);
    // Drop A's runtime before closing the pools so any pending SQLx connection
    // returns on that runtime cannot hold the pool open.
    drop(runtime_a);
    runtime_b.block_on(close_file_pools(first_pool, second_pool, path));

    assert_ne!(first_result.run_id, second_result.run_id);
    assert_eq!(first_result.message.as_deref(), Some("lease_lost"));
    assert_eq!(first_body["prices_refreshing"], true);
    assert_eq!(second_body["prices_refreshing"], true);
    assert_step(&second_body, RefreshMode::Latest, 1, false);
    assert_eq!(first_body.get("refresh_progress"), Some(&Value::Null));
}
