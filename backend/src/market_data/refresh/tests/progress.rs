use super::{
    lease_coordination::{close_file_pools, two_file_pools},
    *,
};
use crate::{
    domain::{
        fundamentals::FundamentalValue,
        market_index::MARKET_INDEXES,
        report_dates::{CalendarSighting, SymbolReportDate},
    },
    market_data::refresh_progress::{planned_steps, ProgressEventKind, RefreshStep, StepOutcome},
    providers::{
        yahoo_fundamentals::{FundamentalsRequest, ListingDetails},
        EarningsCalendarProvider, FakeEarningsCalendarProvider, FakeFundamentalsProvider,
        FundamentalsProvider, PriceHistory, PriceHistoryRequest, ProviderResult,
    },
    state::AppState,
};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use serde_json::{json, Value};
use std::{fmt::Debug, future::Future, pin::Pin, sync::Mutex, time::Duration as StdDuration};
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
    calls: Option<Arc<ProviderCalls>>,
}

#[derive(Default)]
struct ProviderCalls {
    progress: Arc<RefreshProgressStore>,
    calls: Mutex<Vec<(Pass, Option<RefreshStep>)>>,
}

impl<P> Gated<P> {
    fn new(fake: P, gates: &[(Pass, Gate)]) -> Self {
        Self {
            fake,
            gates: gates.to_vec(),
            calls: None,
        }
    }

    fn recording(mut self, calls: &Arc<ProviderCalls>) -> Self {
        self.calls = Some(Arc::clone(calls));
        self
    }

    fn record_call(&self, pass: Pass) {
        if let Some(calls) = &self.calls {
            let active = calls.progress.active_step();
            calls.calls.lock().unwrap().push((pass, active));
        }
    }

    async fn pause_at(&self, pass: Pass) {
        self.record_call(pass);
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
        self.record_call(Pass::CompanyFigures);
        self.fake.listing(request).await
    }
}

#[async_trait::async_trait]
impl EarningsCalendarProvider for Gated<FakeEarningsCalendarProvider> {
    async fn report_date(&self, symbol: &str) -> ProviderResult<SymbolReportDate> {
        self.record_call(Pass::CompanyFigures);
        self.fake.report_date(symbol).await
    }

    async fn calendar(
        &self,
        day: NaiveDate,
        today: NaiveDate,
    ) -> ProviderResult<Vec<CalendarSighting>> {
        self.record_call(Pass::CompanyFigures);
        self.fake.calendar(day, today).await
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
    provider_registry(gates, currency, None, false)
}

fn provider_registry(
    gates: &[(Pass, Gate)],
    currency: &str,
    recording: Option<&Arc<ProviderCalls>>,
    history_rate_limited: bool,
) -> ProviderRegistry {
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
    if history_rate_limited {
        prices.push_response(Err(ProviderError::new(
            "YAHOO",
            ProviderMissingReason::RateLimited,
            "fake limit",
        )));
    } else {
        prices.push_response(Ok(vec![close]));
    }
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

    let mut prices = Gated::new(prices, gates);
    let mut fx = Gated::new(fx, gates);
    let mut figures = Gated::new(figures, gates);
    let mut search = Gated::new(empty_search(MarketDataProvider::Yahoo), gates);
    let mut registry = ProviderRegistry::new();
    if let Some(calls) = recording {
        prices = prices.recording(calls);
        fx = fx.recording(calls);
        figures = figures.recording(calls);
        search = search.recording(calls);
        let calendar = FakeEarningsCalendarProvider::new();
        calendar.push_response(Ok(SymbolReportDate::None));
        registry =
            registry.with_earnings_calendar_provider(Gated::new(calendar, gates).recording(calls));
    }
    registry
        .with_price_provider(MarketDataProvider::Yahoo, prices)
        .with_fx_provider(fx)
        .with_fundamentals_provider(figures)
        .with_symbol_search_provider(MarketDataProvider::Yahoo, search)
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

async fn run_id_at_gate(state: &AppState) -> i64 {
    state
        .market_data
        .active_run(&state.pool, &state.clock)
        .await
        .unwrap()
        .unwrap()
        .run_id
}

async fn forced_fx_error() -> (AppState, i64) {
    let gate = Gate::default();
    let state = fixture(Pass::ExchangeRates, &[(Pass::ExchangeRates, gate.clone())]).await;
    sqlx::query(
        "CREATE TRIGGER fail_fx_write BEFORE INSERT ON fx_rates \
         BEGIN SELECT RAISE(ABORT, 'forced fx failure'); END",
    )
    .execute(&state.pool)
    .await
    .expect("failure trigger");

    let run_id = {
        let mut run = std::pin::pin!(state.market_data.refresh(
            &state.pool,
            &state.clock,
            RefreshTrigger::Manual,
            RefreshPricesRequest {
                mode: RefreshMode::Latest,
                start_date: None,
                end_date: None
            },
        ));
        gate.wait_for(run.as_mut()).await;
        let run_id = run_id_at_gate(&state).await;
        gate.release();
        let error = run.await.expect_err("the FX write must fail");
        assert!(error.to_string().contains("forced fx failure"), "{error}");
        run_id
    };
    (state, run_id)
}

#[tokio::test]
async fn progress_is_cleared_when_a_refresh_fails_or_its_request_is_dropped() {
    let (failed, failed_run) = forced_fx_error().await;
    let inner = &failed.market_data.inner;
    assert!(inner
        .progress
        .view_for_claim(failed_run, &inner.owner)
        .is_none());

    let gate = Gate::default();
    let dropped = fixture(Pass::Prices, &[(Pass::Prices, gate.clone())]).await;
    let mut run = Box::pin(latest_refresh(&dropped, RefreshTrigger::Manual));
    gate.wait_for(run.as_mut()).await;
    let run_id = run_id_at_gate(&dropped).await;
    let inner = &dropped.market_data.inner;
    assert!(inner
        .progress
        .view_for_claim(run_id, &inner.owner)
        .is_some());

    drop(run);

    assert!(inner
        .progress
        .view_for_claim(run_id, &inner.owner)
        .is_none());
}

struct TakeoverFixture {
    holder: AppState,
    provider_gate: Gate,
    heartbeat: Arc<HeartbeatTestControl>,
    other_pool: SqlitePool,
    path: std::path::PathBuf,
}

impl TakeoverFixture {
    async fn new(name: &str) -> Self {
        let (pool, other_pool, path) = two_file_pools(name).await;
        holding(&pool, "SEK").await;
        let provider_gate = Gate::default();
        let holder = leased_state(
            &pool,
            "owner-a",
            StdDuration::from_secs(1),
            Clock::fixed(day()),
            &[(Pass::Prices, provider_gate.clone())],
        );
        let heartbeat = Arc::new(HeartbeatTestControl::default());
        assert!(holder
            .market_data
            .inner
            .heartbeat_test_control
            .set(Arc::clone(&heartbeat))
            .is_ok());
        Self {
            holder,
            provider_gate,
            heartbeat,
            other_pool,
            path,
        }
    }

    async fn take_over(&self, run_id: i64) {
        let claim = market_data_runs::try_claim_run(
            &self.other_pool,
            RefreshTrigger::Manual.as_db_str(),
            "owner-b",
            self.holder.clock.now_utc() + Duration::seconds(10),
            StdDuration::from_secs(1),
        )
        .await
        .expect("takeover completes");
        assert!(
            matches!(claim, market_data_runs::ClaimResult::Claimed { run, .. } if run.id != run_id)
        );
        self.heartbeat.proceed.notify_one();
        self.heartbeat.lost.notified().await;
    }

    async fn close(self) {
        close_file_pools(self.holder.pool, self.other_pool, self.path).await;
    }
}

#[tokio::test]
async fn the_heartbeat_clears_progress_when_the_lease_is_lost() {
    let fixture = TakeoverFixture::new("progress-heartbeat").await;
    let holder = &fixture.holder;
    {
        let mut run = std::pin::pin!(latest_refresh(holder, RefreshTrigger::Manual));
        fixture.provider_gate.wait_for(run.as_mut()).await;
        let run_id = run_id_at_gate(holder).await;
        let inner = &holder.market_data.inner;
        assert!(inner
            .progress
            .view_for_claim(run_id, &inner.owner)
            .is_some());

        fixture.take_over(run_id).await;

        assert!(inner
            .progress
            .view_for_claim(run_id, &inner.owner)
            .is_none());
        assert!(inner
            .progress
            .events()
            .iter()
            .any(|event| { event.run_id == run_id && event.kind == ProgressEventKind::Clear }));
        fixture.provider_gate.release();
        run.await;
    }
    fixture.close().await;
}

#[tokio::test]
async fn finishing_is_reported_while_the_claim_is_still_held() {
    let state = fixture(Pass::Prices, &[]).await;
    let run = latest_refresh(&state, RefreshTrigger::Manual).await;
    assert_eq!(run.status, RefreshRunStatus::Succeeded);
    let events = state.market_data.inner.progress.events();
    assert!(events.iter().all(|event| event.run_id == run.run_id));
    let last_step = events
        .iter()
        .rposition(|event| matches!(event.kind, ProgressEventKind::Finish { .. }))
        .expect("last step finish");
    let position = |kind| {
        events
            .iter()
            .position(|event| event.kind == kind)
            .expect("lifecycle event")
    };
    let finishing = position(ProgressEventKind::Finishing);
    let released = position(ProgressEventKind::ClaimReleased);
    let clear = position(ProgressEventKind::Clear);

    assert!(
        last_step < finishing && finishing < released && released < clear,
        "{events:?}"
    );
}

fn assert_interrupted_pass(state: &AppState, run_id: i64, step: RefreshStep, outcome: StepOutcome) {
    let events = state.market_data.inner.progress.events();
    let mut pass_events = events
        .iter()
        .filter(|event| {
            event.run_id == run_id
                && matches!(
                    event.kind,
                    ProgressEventKind::Begin { .. } | ProgressEventKind::Finish { .. }
                )
        })
        .map(|event| &event.kind);
    assert!(pass_events.any(|kind| *kind == ProgressEventKind::Begin { step, part: None }));
    assert_eq!(
        pass_events.next(),
        Some(&ProgressEventKind::Finish {
            step,
            part: None,
            outcome,
            done: 0
        })
    );
    assert_eq!(pass_events.next(), None, "no later pass can begin");
}

#[tokio::test]
async fn an_interrupted_step_still_logs_its_finish() {
    let (failed, failed_run) = forced_fx_error().await;
    assert_interrupted_pass(
        &failed,
        failed_run,
        RefreshStep::ExchangeRates,
        StepOutcome::Error,
    );

    let fixture = TakeoverFixture::new("progress-interrupted-price").await;
    let holder = &fixture.holder;
    {
        let mut run = std::pin::pin!(latest_refresh(holder, RefreshTrigger::Manual));
        fixture.provider_gate.wait_for(run.as_mut()).await;
        let run_id = run_id_at_gate(holder).await;
        fixture.take_over(run_id).await;
        fixture.provider_gate.release();
        let response = run.await;
        assert_eq!(response.message.as_deref(), Some("lease_lost"));
        assert_interrupted_pass(holder, run_id, RefreshStep::Prices, StepOutcome::LeaseLost);
        assert!(response.items.iter().all(|item| matches!(
            item.kind,
            RefreshItemKind::Price | RefreshItemKind::Dividend
        )));
    }
    fixture.close().await;
}

#[tokio::test]
async fn every_provider_call_happens_inside_a_refresh_step() {
    for mode in [RefreshMode::Latest, RefreshMode::Backfill] {
        let pool = db::testing::memory_pool().await;
        holding(&pool, "USD").await;
        instrument_with_isin(&pool, "UNMAPPED", "AVANZA", "SEK", "US0000000001").await;
        let price_gate = Gate::default();
        let calls = Arc::new(ProviderCalls::default());
        let mut service = MarketDataService::with_provider_registry(provider_registry(
            &[(Pass::Prices, price_gate.clone())],
            "USD",
            Some(&calls),
            false,
        ));
        Arc::get_mut(&mut service.inner).unwrap().progress = Arc::clone(&calls.progress);
        let state = AppState::with_market_data(pool, service).with_clock(Clock::fixed(day()));
        let (trigger, start_date) = match mode {
            RefreshMode::Latest => (RefreshTrigger::Manual, None),
            RefreshMode::Backfill => (
                RefreshTrigger::Backfill,
                Some((day() - Duration::days(10)).to_string()),
            ),
        };
        let mut run = std::pin::pin!(state.market_data.refresh(
            &state.pool,
            &state.clock,
            trigger,
            RefreshPricesRequest {
                mode,
                start_date,
                end_date: None
            },
        ));
        price_gate.wait_for(run.as_mut()).await;
        price_gate.release();
        let response = run.await.expect("refresh completes");

        let recorded_calls = calls.calls.lock().unwrap();
        let mut observed = Vec::new();
        for &(pass, active) in recorded_calls.iter() {
            let expected = match pass {
                Pass::SymbolMatching => RefreshStep::SymbolMatching,
                Pass::Prices => RefreshStep::Prices,
                Pass::ExchangeRates => RefreshStep::ExchangeRates,
                Pass::CompanyFigures => RefreshStep::CompanyFigures,
                Pass::PriceHistory => RefreshStep::PriceHistory,
                Pass::MarketIndexes => RefreshStep::MarketIndexes,
            };
            let active = active.unwrap_or_else(|| panic!("{mode:?} {pass:?} call between steps"));
            // Company figures also searches for sources and completes report-currency FX.
            let shared_with_figures = matches!(pass, Pass::SymbolMatching | Pass::ExchangeRates)
                && active == RefreshStep::CompanyFigures;
            assert!(
                active == expected || shared_with_figures,
                "{mode:?} {pass:?} call in {active:?}"
            );
            if !observed.contains(&active) {
                observed.push(active);
            }
        }
        assert_eq!(observed, planned_steps(mode), "provider call coverage");
        let begun: Vec<_> = calls
            .progress
            .events()
            .iter()
            .filter_map(|event| match event.kind {
                ProgressEventKind::Begin { step, part: None }
                    if event.run_id == response.run_id =>
                {
                    Some(step)
                }
                _ => None,
            })
            .collect();
        assert_eq!(begun, planned_steps(mode));
    }
}

#[tokio::test]
async fn history_provider_stop_skips_the_index_step() {
    let pool = db::testing::memory_pool().await;
    holding(&pool, "SEK").await;
    let gate = Gate::default();
    let service = MarketDataService::with_provider_registry(provider_registry(
        &[(Pass::PriceHistory, gate.clone())],
        "SEK",
        None,
        true,
    ));
    let state = AppState::with_market_data(pool, service).with_clock(Clock::fixed(day()));
    let mut run = std::pin::pin!(latest_refresh(&state, RefreshTrigger::Manual));
    gate.wait_for(run.as_mut()).await;
    gate.release();
    let response = run.await;
    let events = state.market_data.inner.progress.events();
    assert!(events.iter().all(|event| event.run_id == response.run_id));
    assert!(events
        .iter()
        .any(|event| event.kind == ProgressEventKind::Skip(RefreshStep::MarketIndexes)));
    assert!(response
        .items
        .iter()
        .all(|item| item.kind != RefreshItemKind::MarketIndex));
    assert!(!events.iter().any(|event| matches!(
        event.kind,
        ProgressEventKind::Begin {
            step: RefreshStep::MarketIndexes,
            ..
        }
    )));
}
