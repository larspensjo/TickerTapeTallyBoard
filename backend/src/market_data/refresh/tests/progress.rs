use super::{
    lease_coordination::{close_file_pools, two_file_pools},
    *,
};
use crate::{
    db::{fundamental_values, fundamentals_sources, history_topups, report_announcements},
    domain::{
        fundamentals::{FundamentalValue, Metric, PeriodType},
        market_index::MARKET_INDEXES,
        report_dates::{
            AnnouncementChange, AnnouncementDate, AnnouncementKind, CalendarSighting,
            SymbolReportDate,
        },
    },
    market_data::{
        fundamentals_refresh::FundamentalsItemStatus,
        refresh_progress::{planned_steps, ProgressEventKind, RefreshStep, StepOutcome, StepPart},
    },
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
use std::{
    collections::BTreeSet,
    fmt::Debug,
    future::Future,
    pin::Pin,
    sync::{atomic::AtomicUsize, Mutex},
    time::Duration as StdDuration,
};
use tokio::sync::Notify;
use tower::ServiceExt;

#[derive(Clone)]
struct Gate(Arc<GateState>);

#[derive(Default)]
struct GateState {
    calls: AtomicUsize,
    pause_on: usize,
    entered: Notify,
    release: Notify,
}

impl Default for Gate {
    fn default() -> Self {
        Self::on_call(1)
    }
}

impl Gate {
    fn on_call(number: usize) -> Self {
        Self(Arc::new(GateState {
            pause_on: number,
            ..GateState::default()
        }))
    }

    async fn pause_on_call(&self) {
        let call = self.0.calls.fetch_add(1, Ordering::Relaxed) + 1;
        if call == self.0.pause_on {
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
        for (_, gate) in self
            .gates
            .iter()
            .filter(|(candidate, _)| *candidate == pass)
        {
            gate.pause_on_call().await;
        }
    }
}

fn price_call_pass(request: &PriceHistoryRequest) -> Pass {
    if MARKET_INDEXES
        .iter()
        .any(|index| index.provider_symbol == request.symbol)
    {
        Pass::MarketIndexes
    } else if request.start == day() - Duration::days(365 + 30) {
        Pass::PriceHistory
    } else {
        Pass::Prices
    }
}

#[async_trait::async_trait]
impl PriceProvider for Gated<FakePriceProvider> {
    async fn daily_history(&self, request: &PriceHistoryRequest) -> ProviderResult<PriceHistory> {
        self.pause_at(price_call_pass(request)).await;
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
        self.pause_at(Pass::CompanyFigures).await;
        self.fake.report_date(symbol).await
    }

    async fn calendar(
        &self,
        day: NaiveDate,
        today: NaiveDate,
    ) -> ProviderResult<Vec<CalendarSighting>> {
        self.pause_at(Pass::CompanyFigures).await;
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
    assert_eq!(progress.get("total"), Some(&json!(1)));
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
            done: 0,
            total: Some(1),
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

fn counting_state(pool: SqlitePool, registry: ProviderRegistry) -> AppState {
    AppState::with_market_data(pool, MarketDataService::with_provider_registry(registry))
        .with_clock(Clock::fixed(day()))
}

async fn read_at_gates(state: &AppState, gates: &[&Gate]) -> (RefreshPricesResponse, Vec<Value>) {
    let mut run = std::pin::pin!(latest_refresh(state, RefreshTrigger::Manual));
    let mut snapshots = Vec::new();
    for gate in gates {
        gate.wait_for(run.as_mut()).await;
        snapshots.push(data_version(state).await);
        gate.release();
    }
    (run.await, snapshots)
}

fn step_progress<'a>(snapshot: &'a Value, step: &str) -> &'a Value {
    assert_eq!(snapshot["prices_refreshing"], true);
    let progress = &snapshot["refresh_progress"];
    assert_eq!(progress["stage"], "step");
    let index = progress["step_index"].as_u64().expect("active step index") as usize;
    assert_eq!(progress["steps"][index]["id"], step);
    progress
}

fn assert_total(progress: &Value, total: usize) {
    assert_eq!(progress["total"], total, "total in {progress}");
}

async fn held_instrument(pool: &SqlitePool, symbol: &str, exchange: &str, currency: &str) -> i64 {
    let id = instrument(pool, symbol, exchange, currency).await;
    buy(pool, id, "2025-01-01", 1, "100", currency, Some("10")).await;
    id
}

async fn yahoo_listing(pool: &SqlitePool, id: i64, symbol: &str, currency: &str) -> i64 {
    let now = now_iso8601();
    provider_symbols::upsert(
        pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id: id,
            provider: MarketDataProvider::Yahoo,
            provider_symbol: symbol.into(),
            asset_class: None,
            currency: Some(currency.into()),
            enabled: true,
            created_at: now.clone(),
            updated_at: now,
        },
    )
    .await
    .expect("Yahoo mapping")
    .id
}

fn queued_prices(provider: MarketDataProvider, closes: &[(&str, &str)]) -> FakePriceProvider {
    let fake = FakePriceProvider::with_provider(provider);
    for &(symbol, currency) in closes {
        fake.push_response(Ok(vec![DailyClose {
            provider,
            provider_symbol: symbol.into(),
            date: day(),
            close: dec!(100),
            currency: currency.into(),
        }]));
    }
    fake
}

fn queued_fx(currencies: &[&str]) -> FakeFxRateProvider {
    let fx = FakeFxRateProvider::with_provider(FxProvider::Frankfurter);
    for &currency in currencies {
        fx.push_response(Ok(vec![FxRate {
            provider: FxProvider::Frankfurter,
            base: currency.into(),
            quote: "SEK".into(),
            date: day(),
            rate: dec!(10),
        }]));
    }
    fx
}

#[tokio::test]
async fn price_step_counts_instrument_by_source_units() {
    let pool = db::testing::memory_pool().await;
    let both = held_instrument(&pool, "ATALLY.ST", "XSTO", "SEK").await;
    map_yahoo_symbol(&pool, both, "ATALLY.ST", true).await;
    map_nasdaq_symbol(&pool, both, "TEST100", "EQUITIES", "SEK", true).await;
    let yahoo_only = held_instrument(&pool, "BTALLY.ST", "XSTO", "SEK").await;
    map_yahoo_symbol(&pool, yahoo_only, "BTALLY.ST", true).await;
    held_instrument(&pool, "CTALLY.ST", "XSTO", "SEK").await;

    let yahoo = queued_prices(
        MarketDataProvider::Yahoo,
        &[
            ("ATALLY.ST", "SEK"),
            ("BTALLY.ST", "SEK"),
            ("ATALLY.ST", "SEK"),
            ("BTALLY.ST", "SEK"),
            ("^OMXSPI", "SEK"),
        ],
    );
    let nasdaq = queued_prices(MarketDataProvider::NasdaqNordic, &[("TEST100", "SEK")]);
    let second = Gate::on_call(2);
    let third = Gate::on_call(3);
    let gates = [
        (Pass::Prices, second.clone()),
        (Pass::Prices, third.clone()),
    ];
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_price_provider(MarketDataProvider::Yahoo, Gated::new(yahoo, &gates))
            .with_price_provider(MarketDataProvider::NasdaqNordic, Gated::new(nasdaq, &gates))
            .with_fx_provider(queued_fx(&[])),
    );

    let (_, snapshots) = read_at_gates(&state, &[&second, &third]).await;
    let at_second = step_progress(&snapshots[0], "prices");
    let at_third = step_progress(&snapshots[1], "prices");
    assert_total(at_second, 3);
    assert_eq!(at_second["done"], 1);
    assert_eq!(at_third["done"], 2);
}

#[tokio::test]
async fn exchange_rate_step_counts_only_currencies_it_requests() {
    let pool = db::testing::memory_pool().await;
    for (symbol, currency) in [("ATALLY", "SEK"), ("BTALLY", "USD"), ("CTALLY", "EUR")] {
        held_instrument(&pool, symbol, "OTC", currency).await;
    }
    let fx = queued_fx(&["EUR", "USD"]);
    let second = Gate::on_call(2);
    let state = counting_state(
        pool,
        ProviderRegistry::new().with_fx_provider(Gated::new(
            fx.clone(),
            &[(Pass::ExchangeRates, second.clone())],
        )),
    );

    let body = snapshot_at_gate(
        &state,
        &second,
        latest_refresh(&state, RefreshTrigger::Manual),
    )
    .await;
    let bases: Vec<_> = fx.calls().into_iter().map(|call| call.base).collect();
    assert_eq!(bases, ["EUR", "USD"]);
    let progress = step_progress(&body, "exchange_rates");
    assert_total(progress, 2);
    assert_eq!(progress["done"], 1);
}

const YAHOO_SEARCH_ISIN: &str = "US0000000004";
const NASDAQ_SEARCH_ISIN: &str = "US0000000005";

async fn seed_search_cases(pool: &SqlitePool) {
    let enabled = instrument_with_isin(pool, "MAPPED", "AVANZA", "SEK", "US0000000001").await;
    map_yahoo_symbol(pool, enabled, "MAPPED.ST", true).await;
    instrument_with_isin(pool, "KNOWN", "AVANZA", "USD", "US8740391003").await;
    instrument_with_isin(pool, "LOCALSEED", "NASDAQ", "USD", "US0000000002").await;
    instrument(pool, "NOISIN", "AVANZA", "SEK").await;
    let nordic_mapped = instrument(pool, "US0000000003", "XETR", "EUR").await;
    map_nasdaq_symbol(pool, nordic_mapped, "TEST200", "EQUITIES", "EUR", true).await;
    instrument_with_isin(pool, "YAHOOSEARCH", "AVANZA", "SEK", YAHOO_SEARCH_ISIN).await;
    instrument_with_isin(pool, "NORDICSEARCH", "XETR", "EUR", NASDAQ_SEARCH_ISIN).await;
}

fn search_registry(
    registry: ProviderRegistry,
    yahoo: &FakeSymbolSearchProvider,
    nasdaq: &FakeSymbolSearchProvider,
    gate: &Gate,
) -> ProviderRegistry {
    let gates = [(Pass::SymbolMatching, gate.clone())];
    registry
        .with_symbol_search_provider(MarketDataProvider::Yahoo, Gated::new(yahoo.clone(), &gates))
        .with_symbol_search_provider(
            MarketDataProvider::NasdaqNordic,
            Gated::new(nasdaq.clone(), &gates),
        )
}

#[tokio::test]
async fn symbol_matching_predicts_only_instruments_that_search() {
    let pool = db::testing::memory_pool().await;
    seed_search_cases(&pool).await;
    let yahoo = empty_search(MarketDataProvider::Yahoo);
    let nasdaq = empty_search(MarketDataProvider::NasdaqNordic);
    let gate = Gate::default();
    let state = counting_state(
        pool,
        search_registry(
            ProviderRegistry::new().with_fx_provider(queued_fx(&[])),
            &yahoo,
            &nasdaq,
            &gate,
        ),
    );

    let body = snapshot_at_gate(
        &state,
        &gate,
        latest_refresh(&state, RefreshTrigger::Manual),
    )
    .await;
    let yahoo_queries: Vec<_> = yahoo.calls().into_iter().map(|call| call.query).collect();
    let nasdaq_queries: Vec<_> = nasdaq.calls().into_iter().map(|call| call.query).collect();
    assert_eq!(yahoo_queries, [YAHOO_SEARCH_ISIN]);
    // The failed Yahoo match also falls back to Nasdaq, but still represents one instrument.
    assert_eq!(nasdaq_queries, [YAHOO_SEARCH_ISIN, NASDAQ_SEARCH_ISIN]);
    let progress = step_progress(&body, "symbol_matching");
    assert_total(progress, 2);
    assert_eq!(progress["done"], 0);
}

fn report_value(currency: &str) -> FundamentalValue {
    FundamentalValue {
        period_type: PeriodType::Quarter,
        period_end: NaiveDate::from_ymd_opt(2026, 9, 30).unwrap(),
        metric: Metric::Revenue,
        value: dec!(100),
        currency: Some(currency.into()),
    }
}

async fn figures_link(
    pool: &SqlitePool,
    id: i64,
    symbol: Option<&str>,
) -> fundamentals_sources::SourceLink {
    use fundamentals_sources::{
        Classification, FundamentalsSource, LinkDefinition, LinkOrigin, LinkStatus,
    };
    let (source, security_type, classification, status) = if symbol.is_some() {
        (
            Some(FundamentalsSource::Yahoo),
            "EQUITY",
            Classification::Equity,
            LinkStatus::Usable,
        )
    } else {
        (None, "ETF", Classification::Fund, LinkStatus::NotApplicable)
    };
    fundamentals_sources::correct(
        pool,
        id,
        Some(LinkDefinition {
            source,
            symbol: symbol.map(str::to_owned),
            security_type: Some(security_type.into()),
            classification,
            origin: LinkOrigin::Manual,
            status,
            candidates: "[]".into(),
        }),
        None,
        "2026-11-01T12:00:00Z",
    )
    .await
    .expect("figures link")
}

async fn fetched_today(pool: &SqlitePool, id: i64, symbol: &str, report_currency: &str) {
    let link = figures_link(pool, id, Some(symbol)).await;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
    fundamental_values::write_fetch(
        &mut tx,
        &fundamental_values::FetchWrite {
            instrument_id: id,
            expected: Some(link.token),
            discovery: None,
            verified: None,
            values: vec![report_value(report_currency)],
            splits: vec![],
            at: Clock::fixed(day()).now_utc().to_rfc3339(),
            seen_on: day(),
            previous_success_on: None,
            status: fundamentals_sources::AttemptStatus::Succeeded,
            reason: None,
            answered_request_set: Some(crate::providers::yahoo_fundamentals::REQUEST_SET),
        },
    )
    .await
    .expect("stored figures");
    tx.commit().await.unwrap();
}

async fn watched_stock(pool: &SqlitePool, symbol: &str) -> i64 {
    let id = instrument(pool, symbol, "XSTO", "SEK").await;
    set_conviction(pool, id, "HIGH").await;
    id
}

async fn watched_fund(pool: &SqlitePool, symbol: &str) -> i64 {
    let (fund, _) = instruments::upsert(
        pool,
        &instruments::NewInstrument {
            symbol: symbol.into(),
            exchange: "XSTO".into(),
            name: "Tally Test Fund".into(),
            kind: "FUND".into(),
            currency: "SEK".into(),
            isin: None,
        },
    )
    .await
    .expect("fund instrument");
    set_conviction(pool, fund.id, "HIGH").await;
    figures_link(pool, fund.id, None).await;
    fund.id
}

fn figures_response(currency: &str) -> FakeFundamentalsProvider {
    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(vec![report_value(currency)]));
    figures.push_listing(Ok(ListingDetails {
        security_type: Some("EQUITY".into()),
        splits: vec![],
    }));
    figures
}

#[tokio::test]
async fn company_figures_counts_only_due_instruments() {
    let pool = db::testing::memory_pool().await;
    let recent = watched_stock(&pool, "ATALLY.ST").await;
    fetched_today(&pool, recent, "ATALLY.ST", "SEK").await;
    watched_fund(&pool, "BTALLY.ST").await;
    let due = watched_stock(&pool, "CTALLY.ST").await;
    figures_link(&pool, due, Some("CTALLY.ST")).await;

    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Ok(super::fundamentals::complete_quarter(
        "SEK",
        "2026-09-30",
    )));
    figures.push_listing(Ok(ListingDetails {
        security_type: Some("EQUITY".into()),
        splits: vec![],
    }));
    let gate = Gate::default();
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&[]))
            .with_fundamentals_provider(Gated::new(
                figures.clone(),
                &[(Pass::CompanyFigures, gate.clone())],
            )),
    );
    let (run, snapshots) = read_at_gates(&state, &[&gate]).await;

    let reasons: Vec<_> = run
        .fundamentals
        .items
        .iter()
        .map(|item| item.reason.as_deref())
        .collect();
    assert_eq!(reasons, [Some("not_due"), Some("fund_or_etf"), None]);
    assert_eq!(figures.calls()[0].symbol, "CTALLY.ST");
    assert_eq!(figures.calls().len(), 1);
    let progress = step_progress(&snapshots[0], "company_figures");
    assert_eq!(progress["part"]["id"], "figures", "part in {progress}");
    assert_total(progress, 1);
    assert_eq!(progress["done"], 0);
}

async fn unresolved_report_today(pool: &SqlitePool, id: i64) {
    let ticker = report_announcements::ticker(pool, id)
        .await
        .unwrap()
        .expect("US ticker");
    let mut tx = pool.begin().await.unwrap();
    report_announcements::apply(
        &mut tx,
        id,
        &ticker,
        day() - Duration::days(5),
        &[AnnouncementChange::Insert(AnnouncementDate {
            date: day(),
            kind: AnnouncementKind::CompanyAnnounced,
            fiscal_quarter: NaiveDate::from_ymd_opt(2026, 10, 31),
            session: None,
        })],
    )
    .await
    .expect("unresolved announcement");
    tx.commit().await.unwrap();
}

fn reporting_calendar() -> FakeEarningsCalendarProvider {
    let calendar = FakeEarningsCalendarProvider::new();
    calendar.push_response(Ok(SymbolReportDate::None));
    calendar.push_calendar(Ok(vec![]));
    calendar
}

#[tokio::test]
async fn company_figures_parts_follow_its_sub_work() {
    let pool = db::testing::memory_pool().await;
    let stored = watched_stock(&pool, "TALLYSTORED.ST").await;
    fetched_today(&pool, stored, "TALLYSTORED.ST", "USD").await;
    let fx_gate = Gate::default();
    let fx = queued_fx(&["USD"]);
    let state = counting_state(
        pool,
        ProviderRegistry::new().with_fx_provider(Gated::new(
            fx.clone(),
            &[(Pass::ExchangeRates, fx_gate.clone())],
        )),
    );
    let fx_body = snapshot_at_gate(
        &state,
        &fx_gate,
        latest_refresh(&state, RefreshTrigger::Manual),
    )
    .await;

    let pool = db::testing::memory_pool().await;
    let us = instrument(&pool, "TALLYUS", "NASDAQ", "USD").await;
    set_conviction(&pool, us, "HIGH").await;
    yahoo_listing(&pool, us, "TALLYUS", "USD").await;
    unresolved_report_today(&pool, us).await;

    let dates_gate = Gate::default();
    let day_gate = Gate::on_call(2);
    let calendar = reporting_calendar();
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&["USD"]))
            .with_price_provider(
                MarketDataProvider::Yahoo,
                queued_prices(MarketDataProvider::Yahoo, &[("TALLYUS", "USD")]),
            )
            .with_earnings_calendar_provider(Gated::new(
                calendar.clone(),
                &[
                    (Pass::CompanyFigures, dates_gate.clone()),
                    (Pass::CompanyFigures, day_gate.clone()),
                ],
            )),
    );
    let (_, snapshots) = read_at_gates(&state, &[&dates_gate, &day_gate]).await;

    assert_eq!(fx.calls()[0].base, "USD");
    assert_eq!(calendar.calls(), ["TALLYUS"]);
    assert_eq!(calendar.calendar_calls(), [day()]);
    for (body, part) in [&fx_body, &snapshots[0], &snapshots[1]].into_iter().zip([
        "report_currency_rates",
        "report_dates",
        "report_day_checks",
    ]) {
        let progress = step_progress(body, "company_figures");
        assert_eq!(progress["part"]["id"], part, "part in {progress}");
        assert_total(progress, 1);
    }
}

async fn attempted_top_up_today(pool: &SqlitePool, mapping: i64) {
    let mut conn = pool.acquire().await.unwrap();
    assert!(history_topups::begin(
        &mut conn,
        mapping,
        day(),
        day() - Duration::days(395),
        day()
    )
    .await
    .expect("record top-up attempt"));
    history_topups::finish(&mut conn, mapping, day(), None, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn history_step_counts_only_mappings_due_for_a_top_up() {
    let pool = db::testing::memory_pool().await;
    let attempted = held_instrument(&pool, "ATALLY.ST", "XSTO", "SEK").await;
    let mapping = yahoo_listing(&pool, attempted, "ATALLY.ST", "SEK").await;
    attempted_top_up_today(&pool, mapping).await;
    let due = held_instrument(&pool, "BTALLY.ST", "XSTO", "SEK").await;
    map_yahoo_symbol(&pool, due, "BTALLY.ST", true).await;

    // The latest-price calls leave each listing with one close.
    let yahoo = queued_prices(
        MarketDataProvider::Yahoo,
        &[
            ("ATALLY.ST", "SEK"),
            ("BTALLY.ST", "SEK"),
            ("BTALLY.ST", "SEK"),
            ("^OMXSPI", "SEK"),
        ],
    );
    let gate = Gate::default();
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&[]))
            .with_price_provider(
                MarketDataProvider::Yahoo,
                Gated::new(yahoo.clone(), &[(Pass::PriceHistory, gate.clone())]),
            ),
    );
    let body = snapshot_at_gate(
        &state,
        &gate,
        latest_refresh(&state, RefreshTrigger::Manual),
    )
    .await;

    let top_ups: Vec<_> = yahoo
        .calls()
        .into_iter()
        .filter(|call| price_call_pass(call) == Pass::PriceHistory)
        .map(|call| call.symbol)
        .collect();
    assert_eq!(top_ups, ["BTALLY.ST"]);
    let progress = step_progress(&body, "price_history");
    assert_total(progress, 1);
    assert_eq!(progress["done"], 0);
}

#[tokio::test]
async fn market_index_step_counts_needed_indexes() {
    let pool = db::testing::memory_pool().await;
    for symbol in ["ATALLY.ST", "BTALLY.ST"] {
        let id = held_instrument(&pool, symbol, "XSTO", "SEK").await;
        map_yahoo_symbol(&pool, id, symbol, true).await;
    }
    let eur = held_instrument(&pool, "CTALLY.DE", "XSTO", "EUR").await;
    yahoo_listing(&pool, eur, "CTALLY.DE", "EUR").await;
    let yahoo = queued_prices(
        MarketDataProvider::Yahoo,
        &[
            ("ATALLY.ST", "SEK"),
            ("BTALLY.ST", "SEK"),
            ("CTALLY.DE", "EUR"),
            ("ATALLY.ST", "SEK"),
            ("BTALLY.ST", "SEK"),
            ("CTALLY.DE", "EUR"),
            ("^OMXSPI", "SEK"),
            ("^STOXX", "EUR"),
        ],
    );
    let second = Gate::on_call(2);
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&["EUR"]))
            .with_price_provider(
                MarketDataProvider::Yahoo,
                Gated::new(yahoo.clone(), &[(Pass::MarketIndexes, second.clone())]),
            ),
    );
    let body = snapshot_at_gate(
        &state,
        &second,
        latest_refresh(&state, RefreshTrigger::Manual),
    )
    .await;

    let indexes: Vec<_> = yahoo
        .calls()
        .into_iter()
        .filter(|call| price_call_pass(call) == Pass::MarketIndexes)
        .map(|call| call.symbol)
        .collect();
    assert_eq!(indexes, ["^OMXSPI", "^STOXX"]);
    let progress = step_progress(&body, "market_indexes");
    assert_total(progress, 2);
    assert_eq!(progress["done"], 1);
}

#[tokio::test]
async fn predicted_totals_match_the_calls_made() {
    let pool = db::testing::memory_pool().await;
    seed_search_cases(&pool).await;
    let due = held_instrument(&pool, "TALLYUS", "NASDAQ", "USD").await;
    yahoo_listing(&pool, due, "TALLYUS", "USD").await;
    figures_link(&pool, due, Some("TALLYUS")).await;
    unresolved_report_today(&pool, due).await;
    let recent = held_instrument(&pool, "TALLYRECENT.ST", "XSTO", "SEK").await;
    let mapping = yahoo_listing(&pool, recent, "TALLYRECENT.ST", "SEK").await;
    map_nasdaq_symbol(&pool, recent, "TEST300", "EQUITIES", "SEK", true).await;
    fetched_today(&pool, recent, "TALLYRECENT.ST", "GBP").await;
    attempted_top_up_today(&pool, mapping).await;
    let fund = watched_fund(&pool, "TALLYFUND.ST").await;
    map_yahoo_symbol(&pool, fund, "TALLYFUND.ST", true).await;

    let yahoo_search = empty_search(MarketDataProvider::Yahoo);
    let nasdaq_search = empty_search(MarketDataProvider::NasdaqNordic);
    let yahoo_price = queued_prices(
        MarketDataProvider::Yahoo,
        &[
            ("TALLYUS", "USD"),
            ("TALLYFUND.ST", "SEK"),
            ("TALLYRECENT.ST", "SEK"),
            ("TALLYUS", "USD"),
            ("^OMXSPI", "SEK"),
            ("^GSPC", "USD"),
        ],
    );
    let nasdaq_price = queued_prices(MarketDataProvider::NasdaqNordic, &[("TEST300", "SEK")]);
    let fx = queued_fx(&["USD", "GBP", "CAD"]);
    let figures = figures_response("CAD");
    let calendar = reporting_calendar();

    let search_gate = Gate::default();
    let price_gate = Gate::default();
    let fx_gate = Gate::default();
    let first_report_fx_gate = Gate::on_call(2);
    let dates_gate = Gate::default();
    let figures_gate = Gate::default();
    let day_gate = Gate::on_call(2);
    let second_report_fx_gate = Gate::on_call(3);
    let history_gate = Gate::default();
    let index_gate = Gate::default();
    let registry = search_registry(
        ProviderRegistry::new(),
        &yahoo_search,
        &nasdaq_search,
        &search_gate,
    )
    .with_price_provider(
        MarketDataProvider::Yahoo,
        Gated::new(
            yahoo_price.clone(),
            &[
                (Pass::Prices, price_gate.clone()),
                (Pass::PriceHistory, history_gate.clone()),
                (Pass::MarketIndexes, index_gate.clone()),
            ],
        ),
    )
    .with_price_provider(MarketDataProvider::NasdaqNordic, nasdaq_price.clone())
    .with_fx_provider(Gated::new(
        fx.clone(),
        &[
            (Pass::ExchangeRates, fx_gate.clone()),
            (Pass::ExchangeRates, first_report_fx_gate.clone()),
            (Pass::ExchangeRates, second_report_fx_gate.clone()),
        ],
    ))
    .with_fundamentals_provider(Gated::new(
        figures.clone(),
        &[(Pass::CompanyFigures, figures_gate.clone())],
    ))
    .with_earnings_calendar_provider(Gated::new(
        calendar.clone(),
        &[
            (Pass::CompanyFigures, dates_gate.clone()),
            (Pass::CompanyFigures, day_gate.clone()),
        ],
    ));
    let state = counting_state(pool, registry);
    let (run, snapshots) = read_at_gates(
        &state,
        &[
            &search_gate,
            &price_gate,
            &fx_gate,
            &first_report_fx_gate,
            &dates_gate,
            &figures_gate,
            &day_gate,
            &second_report_fx_gate,
            &history_gate,
            &index_gate,
        ],
    )
    .await;
    assert_eq!(run.status, RefreshRunStatus::Succeeded, "{:?}", run.items);

    let searched: BTreeSet<_> = yahoo_search
        .calls()
        .into_iter()
        .chain(nasdaq_search.calls())
        .map(|call| call.query)
        .collect();
    let price_calls = yahoo_price.calls();
    let units_in = |pass| {
        price_calls
            .iter()
            .filter(|call| price_call_pass(call) == pass)
            .count()
    };
    let fx_calls = fx.calls();
    assert_eq!(
        fx_calls
            .iter()
            .map(|call| call.base.as_str())
            .collect::<Vec<_>>(),
        ["USD", "GBP", "CAD"]
    );
    let currencies = |base: &str| fx_calls.iter().filter(|call| call.base == base).count();
    let fetched: BTreeSet<_> = figures
        .calls()
        .into_iter()
        .chain(figures.listing_calls())
        .map(|call| call.symbol)
        .collect();

    use RefreshStep::*;
    use StepPart::*;
    let work = [
        (SymbolMatching, "symbol_matching", None, searched.len()),
        (
            Prices,
            "prices",
            None,
            units_in(Pass::Prices) + nasdaq_price.calls().len(),
        ),
        (ExchangeRates, "exchange_rates", None, currencies("USD")),
        (
            CompanyFigures,
            "company_figures",
            Some((ReportCurrencyRates, "report_currency_rates")),
            currencies("GBP"),
        ),
        (
            CompanyFigures,
            "company_figures",
            Some((ReportDates, "report_dates")),
            calendar.calls().len(),
        ),
        (
            CompanyFigures,
            "company_figures",
            Some((Figures, "figures")),
            fetched.len(),
        ),
        (
            CompanyFigures,
            "company_figures",
            Some((ReportDayChecks, "report_day_checks")),
            calendar.calendar_calls().len(),
        ),
        (
            CompanyFigures,
            "company_figures",
            Some((ReportCurrencyRates, "report_currency_rates")),
            currencies("CAD"),
        ),
        (
            PriceHistory,
            "price_history",
            None,
            units_in(Pass::PriceHistory),
        ),
        (
            MarketIndexes,
            "market_indexes",
            None,
            units_in(Pass::MarketIndexes),
        ),
    ];
    let sizes: Vec<_> = work.iter().map(|(_, _, _, units)| *units).collect();
    assert_eq!(
        sizes,
        [2, 4, 1, 1, 1, 1, 1, 1, 1, 2],
        "recorded fixture work"
    );

    // Match finish events in execution order so the two report-currency
    // completions are checked independently.
    let events = state.market_data.inner.progress.events();
    let mut finishes = events.iter().filter(|event| event.run_id == run.run_id);
    for ((step, id, part, units), body) in work.into_iter().zip(&snapshots) {
        let progress = step_progress(body, id);
        assert_total(progress, units);
        if let Some((_, part_id)) = part {
            assert_eq!(progress["part"]["id"], part_id);
        }
        let (done, total) = finishes
            .find_map(|event| match event.kind {
                ProgressEventKind::Finish {
                    step: ended,
                    part: ended_part,
                    done,
                    total,
                    ..
                } if ended == step && ended_part == part.map(|(kind, _)| kind) => {
                    Some((done, total))
                }
                _ => None,
            })
            .expect("finish event for the observed work");
        assert_eq!(total, Some(units), "final total for {id}, {part:?}");
        assert_eq!(done, units, "final done for {id}, {part:?}");
        assert_eq!(Some(done), total, "finished count for {id}, {part:?}");
    }
}

async fn correct_yahoo_mapping(state: &AppState, id: i64, symbol: &str) {
    let response = request_json(
        state,
        Request::put(format!("/api/instruments/{id}/provider-symbols/YAHOO"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"provider_symbol": symbol, "currency": "SEK"}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(response["provider_symbol"], symbol);
}

async fn assert_yahoo_mapping(state: &AppState, id: i64, symbol: &str) {
    let mapping =
        provider_symbols::find_by_instrument_provider(&state.pool, id, MarketDataProvider::Yahoo)
            .await
            .unwrap()
            .expect("corrected mapping");
    assert!(mapping.enabled);
    assert_eq!(mapping.provider_symbol, symbol);
}

#[tokio::test]
async fn a_manual_mapping_correction_during_a_refresh_survives() {
    let pool = db::testing::memory_pool().await;
    let a = held_instrument(&pool, "ATALLY.ST", "XSTO", "SEK").await;
    let b = held_instrument(&pool, "BTALLY.ST", "XSTO", "SEK").await;
    map_yahoo_symbol(&pool, a, "ATALLY.ST", true).await;
    map_yahoo_symbol(&pool, b, "BOLD.ST", true).await;
    let yahoo = queued_prices(
        MarketDataProvider::Yahoo,
        &[
            ("ATALLY.ST", "SEK"),
            ("BNEW.ST", "SEK"),
            ("ATALLY.ST", "SEK"),
            ("BNEW.ST", "SEK"),
            ("^OMXSPI", "SEK"),
        ],
    );
    let gate = Gate::default();
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&[]))
            .with_price_provider(
                MarketDataProvider::Yahoo,
                Gated::new(yahoo.clone(), &[(Pass::Prices, gate.clone())]),
            ),
    );
    let mut run = std::pin::pin!(latest_refresh(&state, RefreshTrigger::Manual));
    gate.wait_for(run.as_mut()).await;
    correct_yahoo_mapping(&state, b, "BNEW.ST").await;
    gate.release();
    run.await;
    let requested: Vec<_> = yahoo
        .calls()
        .into_iter()
        .filter(|call| price_call_pass(call) == Pass::Prices)
        .map(|call| call.symbol)
        .collect();
    assert_eq!(requested, ["ATALLY.ST", "BNEW.ST"]);
    assert_yahoo_mapping(&state, b, "BNEW.ST").await;

    let pool = db::testing::memory_pool().await;
    instrument_with_isin(&pool, "ATALLY", "AVANZA", "SEK", "US0000000006").await;
    // The local NASDAQ seed would overwrite the correction if B still looked
    // unmapped when its turn came, after the earlier AVANZA search.
    let b = instrument(&pool, "BTALLY", "NASDAQ", "SEK").await;
    let search = empty_search(MarketDataProvider::Yahoo);
    let gate = Gate::default();
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&[]))
            .with_symbol_search_provider(
                MarketDataProvider::Yahoo,
                Gated::new(search.clone(), &[(Pass::SymbolMatching, gate.clone())]),
            ),
    );
    let mut run = std::pin::pin!(latest_refresh(&state, RefreshTrigger::Manual));
    gate.wait_for(run.as_mut()).await;
    correct_yahoo_mapping(&state, b, "BMANUAL.ST").await;
    gate.release();
    run.await;
    assert_eq!(search.calls()[0].query, "US0000000006");
    assert_yahoo_mapping(&state, b, "BMANUAL.ST").await;
}

#[tokio::test]
async fn a_rate_limit_skips_every_later_figures_target_whatever_its_due_state() {
    let pool = db::testing::memory_pool().await;
    let a = watched_stock(&pool, "ATALLY.ST").await;
    figures_link(&pool, a, Some("ATALLY.ST")).await;
    let b = watched_stock(&pool, "BTALLY.ST").await;
    fetched_today(&pool, b, "BTALLY.ST", "SEK").await;
    let c = watched_fund(&pool, "CTALLY.ST").await;
    let d = watched_stock(&pool, "DTALLY.ST").await;
    figures_link(&pool, d, Some("DTALLY.ST")).await;

    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Err(ProviderError::with_http_status(
        "YAHOO",
        429,
        "fake limit",
    )));
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&[]))
            .with_fundamentals_provider(figures.clone()),
    );
    let response = latest_refresh(&state, RefreshTrigger::Manual).await;
    let outcomes: Vec<_> = response
        .fundamentals
        .items
        .iter()
        .map(|item| (item.instrument_id, item.status, item.reason.as_deref()))
        .collect();
    use FundamentalsItemStatus::{Failed, Skipped};
    assert_eq!(
        outcomes,
        [
            (a, Failed, Some("rate_limited")),
            (b, Skipped, Some("skipped_rate_limited")),
            (c, Skipped, Some("skipped_rate_limited")),
            (d, Skipped, Some("skipped_rate_limited")),
        ]
    );
    assert_eq!(figures.calls().len(), 1);
    assert_eq!(figures.calls()[0].symbol, "ATALLY.ST");
}

#[tokio::test]
async fn rate_limited_figures_still_complete_their_count() {
    let pool = db::testing::memory_pool().await;
    for symbol in ["ATALLY.ST", "BTALLY.ST", "CTALLY.ST"] {
        let id = watched_stock(&pool, symbol).await;
        figures_link(&pool, id, Some(symbol)).await;
    }
    let figures = FakeFundamentalsProvider::new();
    figures.push_response(Err(ProviderError::with_http_status(
        "YAHOO",
        429,
        "fake limit",
    )));
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&[]))
            .with_fundamentals_provider(figures.clone())
            .with_earnings_calendar_provider(FakeEarningsCalendarProvider::new()),
    );
    let run = latest_refresh(&state, RefreshTrigger::Manual).await;
    assert_eq!(figures.calls().len(), 1);
    let events = state.market_data.inner.progress.events();
    let mut parts = events.iter().filter(|event| event.run_id == run.run_id);
    assert!(parts.any(|event| event.kind
        == ProgressEventKind::Finish {
            step: RefreshStep::CompanyFigures,
            part: Some(StepPart::Figures),
            outcome: StepOutcome::Completed,
            done: 3,
            total: Some(3),
        }));
    assert!(parts.any(|event| event.kind
        == ProgressEventKind::Begin {
            step: RefreshStep::CompanyFigures,
            part: Some(StepPart::ReportDayChecks),
        }));
}

#[tokio::test]
async fn failed_presence_check_preparation_finishes_the_report_day_checks_part() {
    let pool = db::testing::memory_pool().await;
    let id = watched_stock(&pool, "TALLY.ST").await;
    figures_link(&pool, id, Some("TALLY.ST")).await;
    let figures_gate = Gate::default();
    let state = counting_state(
        pool.clone(),
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&[]))
            .with_fundamentals_provider(Gated::new(
                figures_response("SEK"),
                &[(Pass::CompanyFigures, figures_gate.clone())],
            ))
            .with_earnings_calendar_provider(FakeEarningsCalendarProvider::new()),
    );

    let mut refresh = std::pin::pin!(latest_refresh(&state, RefreshTrigger::Manual));
    figures_gate.wait_for(refresh.as_mut()).await;
    // The first calendar visit has finished. Fail resolution on the next visit.
    sqlx::query("DROP TABLE report_announcements")
        .execute(&pool)
        .await
        .unwrap();
    figures_gate.release();
    let run = refresh.await;

    assert!(state
        .market_data
        .inner
        .progress
        .events()
        .iter()
        .any(|event| {
            event.run_id == run.run_id
                && event.kind
                    == ProgressEventKind::Finish {
                        step: RefreshStep::CompanyFigures,
                        part: Some(StepPart::ReportDayChecks),
                        outcome: StepOutcome::Error,
                        done: 0,
                        total: None,
                    }
        }));
}

struct CalendarGates {
    fake: FakeEarningsCalendarProvider,
    gates: [(&'static str, Gate); 4],
}

#[async_trait::async_trait]
impl EarningsCalendarProvider for CalendarGates {
    async fn report_date(&self, symbol: &str) -> ProviderResult<SymbolReportDate> {
        let (_, gate) = self
            .gates
            .iter()
            .find(|(ticker, _)| *ticker == symbol)
            .unwrap();
        gate.pause_on_call().await;
        self.fake.report_date(symbol).await
    }

    async fn calendar(
        &self,
        day: NaiveDate,
        today: NaiveDate,
    ) -> ProviderResult<Vec<CalendarSighting>> {
        self.fake.calendar(day, today).await
    }
}

#[tokio::test]
async fn report_date_lookups_count_as_each_call_returns() {
    let pool = db::testing::memory_pool().await;
    let symbols = ["ATALLY", "BTALLY", "CTALLY", "DTALLY"];
    let calendar = FakeEarningsCalendarProvider::new();
    for symbol in symbols {
        let id = instrument(&pool, symbol, "NASDAQ", "USD").await;
        set_conviction(&pool, id, "HIGH").await;
        yahoo_listing(&pool, id, symbol, "USD").await;
        calendar.push_response(Ok(SymbolReportDate::None));
    }
    let [a, b, c, d] = symbols.map(|_| Gate::default());
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&["USD"]))
            .with_price_provider(
                MarketDataProvider::Yahoo,
                queued_prices(
                    MarketDataProvider::Yahoo,
                    &symbols.map(|symbol| (symbol, "USD")),
                ),
            )
            .with_earnings_calendar_provider(CalendarGates {
                fake: calendar.clone(),
                gates: [
                    (symbols[0], a.clone()),
                    (symbols[1], b.clone()),
                    (symbols[2], c.clone()),
                    (symbols[3], d.clone()),
                ],
            }),
    );
    let mut run = std::pin::pin!(latest_refresh(&state, RefreshTrigger::Manual));
    for gate in [&a, &b, &c, &d] {
        gate.wait_for(run.as_mut()).await;
    }
    a.release();
    b.release();
    // Drive the two released futures to completion; the other two still wait
    // on their gates, so response processing cannot have started.
    assert!(futures::poll!(run.as_mut()).is_pending());
    assert_eq!(calendar.calls().len(), 2);
    let body = data_version(&state).await;
    let progress = step_progress(&body, "company_figures");
    assert_eq!(progress["part"]["id"], "report_dates");
    assert_total(progress, 4);
    assert_eq!(progress["done"], 2);
    c.release();
    d.release();
    run.await;
    assert_eq!(calendar.calls().len(), 4);
}

#[tokio::test]
async fn a_stopped_history_pass_ends_its_step_short() {
    let pool = db::testing::memory_pool().await;
    for symbol in ["ATALLY.ST", "BTALLY.ST"] {
        let id = held_instrument(&pool, symbol, "XSTO", "SEK").await;
        yahoo_listing(&pool, id, symbol, "SEK").await;
    }
    let prices = queued_prices(
        MarketDataProvider::Yahoo,
        &[("ATALLY.ST", "SEK"), ("BTALLY.ST", "SEK")],
    );
    prices.push_response(Err(ProviderError::with_http_status(
        "YAHOO",
        429,
        "fake limit",
    )));
    let state = counting_state(
        pool,
        ProviderRegistry::new()
            .with_fx_provider(queued_fx(&[]))
            .with_price_provider(MarketDataProvider::Yahoo, prices.clone()),
    );
    let run = latest_refresh(&state, RefreshTrigger::Manual).await;
    assert_eq!(
        prices
            .calls()
            .iter()
            .filter(|call| price_call_pass(call) == Pass::PriceHistory)
            .count(),
        1
    );
    let events = state.market_data.inner.progress.events();
    assert!(events.iter().any(|event| event.run_id == run.run_id
        && event.kind
            == ProgressEventKind::Finish {
                step: RefreshStep::PriceHistory,
                part: None,
                outcome: StepOutcome::ProviderStopped,
                done: 1,
                total: Some(2),
            }));
    assert!(events.iter().any(|event| event.run_id == run.run_id
        && event.kind == ProgressEventKind::Skip(RefreshStep::MarketIndexes)));
    assert!(!events.iter().any(|event| matches!(
        event.kind,
        ProgressEventKind::Begin {
            step: RefreshStep::MarketIndexes,
            ..
        }
    )));
}
