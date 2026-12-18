use super::*;
use crate::{
    api::test_support::holdings_by_symbol,
    db::dividends::{self, StoredDividends},
    providers::YahooChartClient,
    state::AppState,
};
use rust_decimal::Decimal;
use serde_json::{json, Value};

const SYMBOL: &str = "ZZSWITCH";
const YAHOO_SYMBOL: &str = "ZZSWITCH.L";
const REFUSAL: &str = "price_in_subunit_currency";

fn date(value: &str) -> NaiveDate {
    value.parse().unwrap()
}

fn today() -> NaiveDate {
    date("2026-04-30")
}

fn close(symbol: &str, date: NaiveDate, currency: &str, close: Decimal) -> DailyClose {
    DailyClose {
        provider: MarketDataProvider::Yahoo,
        provider_symbol: symbol.to_owned(),
        date,
        close,
        currency: currency.to_owned(),
    }
}

fn no_data() -> ProviderError {
    ProviderError::new(
        "YAHOO",
        ProviderMissingReason::NoDataInRange,
        "no fixture closes",
    )
}

fn push_gbp_fx(provider: &FakeFxRateProvider, date: NaiveDate) {
    provider.push_response(Ok(vec![FxRate {
        provider: FxProvider::Frankfurter,
        base: "GBP".to_owned(),
        quote: "SEK".to_owned(),
        date,
        rate: dec!(10),
    }]));
}

fn push_chart(
    provider: &FakePriceProvider,
    day: NaiveDate,
    currency: &str,
    close: u32,
    dividend: Option<u32>,
) {
    let timestamp = day.and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp();
    let mut result = json!({
        "meta": {"symbol": YAHOO_SYMBOL, "currency": currency, "gmtoffset": 0},
        "timestamp": [timestamp],
        "indicators": {"quote": [{"close": [close]}]}
    });
    if let Some(amount) = dividend {
        result["events"] = json!({
            "dividends": {(timestamp.to_string()): {"date": timestamp, "amount": amount}}
        });
    }
    let body = json!({"chart": {"result": [result], "error": null}});
    provider.push_history_response(YahooChartClient::parse_response(
        YAHOO_SYMBOL,
        &body.to_string(),
    ));
}

async fn map_gbp(pool: &SqlitePool, id: i64) {
    provider_symbols::upsert(
        pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id: id,
            provider: MarketDataProvider::Yahoo,
            provider_symbol: YAHOO_SYMBOL.to_owned(),
            asset_class: None,
            currency: Some("GBP".to_owned()),
            enabled: true,
            created_at: now_iso8601(),
            updated_at: now_iso8601(),
        },
    )
    .await
    .unwrap();
}

async fn fixture(currency: &str) -> (AppState, i64, FakePriceProvider, FakeFxRateProvider) {
    let price = FakePriceProvider::with_provider(MarketDataProvider::Yahoo);
    let fx = FakeFxRateProvider::with_provider(FxProvider::Frankfurter);
    let (pool, service) = test_state(price.clone(), fx.clone()).await;
    let id = instrument(&pool, SYMBOL, "XLON", currency).await;
    buy(&pool, id, "2026-01-02", 1, "2", currency, Some("10")).await;
    map_gbp(&pool, id).await;
    let state = AppState::with_market_data(pool, service).with_clock(Clock::fixed(today()));
    (state, id, price, fx)
}

async fn refresh(state: &AppState, mode: RefreshMode) -> RefreshPricesResponse {
    state
        .market_data
        .refresh(
            &state.pool,
            &state.clock,
            match mode {
                RefreshMode::Latest => RefreshTrigger::Manual,
                RefreshMode::Backfill => RefreshTrigger::Backfill,
            },
            RefreshPricesRequest {
                mode,
                start_date: None,
                end_date: None,
            },
        )
        .await
        .unwrap()
}

async fn mapping(pool: &SqlitePool, id: i64) -> provider_symbols::ProviderSymbolRow {
    provider_symbols::find_by_instrument_provider(pool, id, MarketDataProvider::Yahoo)
        .await
        .unwrap()
        .expect("Yahoo mapping")
}

async fn stored_closes(pool: &SqlitePool) -> Vec<(NaiveDate, String, Decimal)> {
    prices::list(pool)
        .await
        .unwrap()
        .into_iter()
        .map(|row| {
            (
                row.date_value().unwrap(),
                row.currency.clone(),
                row.close_decimal().unwrap(),
            )
        })
        .collect()
}

async fn market_value(state: &AppState) -> Value {
    holdings_by_symbol(state).await[SYMBOL]["valuation"]["market_value_base"].clone()
}

fn assert_unpriced(value: &Value) {
    assert_eq!(value["status"], "unavailable", "{value}");
    assert!(
        value["reasons"]
            .as_array()
            .is_some_and(|reasons| reasons.contains(&json!(REFUSAL))),
        "{value}"
    );
}

fn item(response: &RefreshPricesResponse, id: i64, kind: RefreshItemKind) -> &RefreshItem {
    response
        .items
        .iter()
        .find(|item| item.instrument_id == Some(id) && item.kind == kind)
        .unwrap_or_else(|| panic!("expected {kind:?} item in {:?}", response.items))
}

fn assert_refusal(item: &RefreshItem) {
    assert_eq!(
        (item.status, item.reason.as_deref(), item.rows_written),
        (RefreshItemStatus::Failed, Some(REFUSAL), 0),
        "{item:?}"
    );
}

#[tokio::test]
async fn pence_closes_are_refused_in_latest_and_backfill() {
    let (state, id, price, fx) = fixture("GBP").await;
    let mut results = Vec::new();
    for mode in [RefreshMode::Latest, RefreshMode::Backfill] {
        price.push_response(Ok(vec![close(YAHOO_SYMBOL, today(), "GBp", dec!(100))]));
        if mode == RefreshMode::Latest {
            price.push_response(Err(no_data())); // The optional history top-up has no closes.
        }
        push_gbp_fx(&fx, today());
        let response = refresh(&state, mode).await;
        let rows = stored_closes(&state.pool).await;
        let value = market_value(&state).await;
        results.push((
            response,
            rows,
            value,
            mapping(&state.pool, id).await.enabled,
        ));
    }

    for (response, rows, value, enabled) in results {
        assert!(
            rows.is_empty(),
            "{:?} stored {rows:?}, Holdings returned {value}, and the run reported {} failed items",
            response.mode,
            response.failed_items
        );
        assert_refusal(item(&response, id, RefreshItemKind::Price));
        assert!(enabled);
        assert_unpriced(&value);
    }
}

#[tokio::test]
async fn history_topup_refuses_pence_closes() {
    let (state, id, price, fx) = fixture("GBP").await;
    price.push_response(Ok(vec![close(YAHOO_SYMBOL, today(), "GBP", dec!(1))]));
    price.push_response(Ok(vec![close(
        YAHOO_SYMBOL,
        date("2026-03-10"),
        "GBp",
        dec!(100),
    )]));
    push_gbp_fx(&fx, today());

    let response = refresh(&state, RefreshMode::Latest).await;
    assert_eq!(
        stored_closes(&state.pool).await,
        [(today(), "GBP".to_owned(), dec!(1))]
    );
    assert_refusal(item(&response, id, RefreshItemKind::History));
}

#[tokio::test]
async fn symbol_recovery_skips_a_pence_candidate() {
    const CANDIDATE: &str = "ZZSWITCH-NEW.L";

    let pool = db::memory_pool().await.unwrap();
    let id = instrument_with_isin(&pool, SYMBOL, "AVANZA", "GBP", "US0000000001").await;
    buy(&pool, id, "2026-01-02", 1, "2", "GBP", Some("10")).await;
    map_gbp(&pool, id).await;

    let price = FakePriceProvider::with_provider(MarketDataProvider::Yahoo);
    price.push_response(Err(no_data()));
    price.push_response(Ok(vec![close(CANDIDATE, today(), "GBp", dec!(100))]));
    let search = FakeSymbolSearchProvider::with_provider(MarketDataProvider::Yahoo);
    search.push_response(Ok(vec![SymbolSearchMatch {
        provider: MarketDataProvider::Yahoo,
        provider_symbol: CANDIDATE.to_owned(),
        quote_type: Some("EQUITY".to_owned()),
        exchange: Some("LSE".to_owned()),
        name: Some(SYMBOL.to_owned()),
        asset_class: None,
        currency: Some("GBp".to_owned()),
    }]));
    search.push_response(Ok(Vec::new())); // The name search adds no candidates.
    let fx = FakeFxRateProvider::with_provider(FxProvider::Frankfurter);
    push_gbp_fx(&fx, today());
    let service = MarketDataService::with_symbol_search_providers(price.clone(), fx, search);
    let state = AppState::with_market_data(pool, service).with_clock(Clock::fixed(today()));

    refresh(&state, RefreshMode::Backfill).await;

    let calls = price.price_calls();
    assert_eq!(
        calls
            .iter()
            .map(|call| call.symbol.as_str())
            .collect::<Vec<_>>(),
        [YAHOO_SYMBOL, CANDIDATE]
    );
    let row = mapping(&state.pool, id).await;
    assert_eq!(
        (
            row.provider_symbol.as_str(),
            row.currency.as_deref(),
            row.enabled
        ),
        (YAHOO_SYMBOL, Some("GBP"), true)
    );
    assert!(stored_closes(&state.pool).await.is_empty());
}

#[tokio::test]
async fn instrument_in_a_subunit_currency_is_never_valued_as_its_main_unit() {
    let (state, id, price, fx) = fixture("GBp").await;
    price.push_response(Ok(vec![close(YAHOO_SYMBOL, today(), "GBP", dec!(1))]));
    push_gbp_fx(&fx, today());

    let response = refresh(&state, RefreshMode::Backfill).await;
    let rows = stored_closes(&state.pool).await;
    let calls = fx.calls();
    assert!(
        rows.is_empty()
            && calls
                .iter()
                .all(|call| !call.base.eq_ignore_ascii_case("GBP")),
        "stored closes: {rows:?}, FX requests: {calls:?}"
    );
    assert_refusal(item(&response, id, RefreshItemKind::Price));
    assert_eq!(
        response
            .items
            .iter()
            .filter(|item| item.kind == RefreshItemKind::Fx)
            .map(|item| (item.status, item.reason.as_deref(), item.rows_written))
            .collect::<Vec<_>>(),
        [(
            RefreshItemStatus::Unavailable,
            Some("fx_subunit_currency"),
            0
        )]
    );
    assert_unpriced(&market_value(&state).await);
}

#[tokio::test]
async fn mirror_case_refusal_keeps_the_mapping_currency() {
    let (state, id, price, _) = fixture("GBp").await;
    price.push_response(Ok(vec![close(YAHOO_SYMBOL, today(), "GBP", dec!(1))]));
    price.push_response(Ok(vec![close(
        YAHOO_SYMBOL,
        date("2026-03-10"),
        "GBP",
        dec!(1),
    )]));

    let response = refresh(&state, RefreshMode::Latest).await;
    assert_refusal(item(&response, id, RefreshItemKind::Price));
    assert_refusal(item(&response, id, RefreshItemKind::History));
    assert!(stored_closes(&state.pool).await.is_empty());
    let row = mapping(&state.pool, id).await;
    assert_eq!((row.enabled, row.currency.as_deref()), (true, Some("GBP")));
}

#[tokio::test]
async fn parsed_pence_chart_is_refused_through_refresh_and_marks_the_mapping() {
    let (state, id, price, fx) = fixture("GBP").await;
    push_chart(&price, today(), "GBp", 100, None);
    push_gbp_fx(&fx, today());

    let response = refresh(&state, RefreshMode::Backfill).await;
    let rows = stored_closes(&state.pool).await;
    let value = market_value(&state).await;
    assert!(
        rows.is_empty(),
        "stored closes: {rows:?}, Holdings: {value}"
    );
    assert_refusal(item(&response, id, RefreshItemKind::Price));
    let row = mapping(&state.pool, id).await;
    assert_eq!((row.enabled, row.currency.as_deref()), (true, Some("GBp")));
    assert_unpriced(&value);
}

#[tokio::test]
async fn a_later_main_unit_quote_clears_the_subunit_marking() {
    let (state, id, price, fx) = fixture("GBP").await;
    push_chart(&price, today(), "GBp", 100, None);
    push_gbp_fx(&fx, today());

    let refused = refresh(&state, RefreshMode::Backfill).await;
    let refused_rows = stored_closes(&state.pool).await;
    let marked = mapping(&state.pool, id).await;

    let later = today().succ_opt().unwrap();
    let state = state.with_clock(Clock::fixed(later));
    push_chart(&price, later, "GBP", 1, None);
    push_gbp_fx(&fx, later);
    refresh(&state, RefreshMode::Backfill).await;

    assert!(refused_rows.is_empty(), "first run stored {refused_rows:?}");
    assert_refusal(item(&refused, id, RefreshItemKind::Price));
    assert_eq!(
        (marked.enabled, marked.currency.as_deref()),
        (true, Some("GBp"))
    );
    assert_eq!(
        stored_closes(&state.pool).await,
        [(later, "GBP".to_owned(), dec!(1))]
    );
    let row = mapping(&state.pool, id).await;
    assert_eq!((row.enabled, row.currency.as_deref()), (true, Some("GBP")));
    let value = market_value(&state).await;
    assert_eq!(value["status"], "available", "{value}");
    assert_eq!(value["value"], "10.00");
}

#[tokio::test]
async fn topup_only_refusal_marks_the_mapping_and_a_later_topup_clears_it() {
    let (state, id, price, fx) = fixture("GBP").await;
    let history_day = date("2026-03-10");
    push_chart(&price, today(), "GBP", 1, None);
    push_chart(&price, history_day, "GBp", 100, None);
    push_gbp_fx(&fx, today());

    let refused = refresh(&state, RefreshMode::Latest).await;
    let refused_rows = stored_closes(&state.pool).await;
    let marked = mapping(&state.pool, id).await;

    let later = today().succ_opt().unwrap();
    let state = state.with_clock(Clock::fixed(later));
    push_chart(&price, later, "GBP", 2, None);
    push_chart(&price, history_day, "GBP", 1, None);
    push_gbp_fx(&fx, later);
    let accepted = refresh(&state, RefreshMode::Latest).await;

    assert_eq!(refused_rows, [(today(), "GBP".to_owned(), dec!(1))]);
    assert_refusal(item(&refused, id, RefreshItemKind::History));
    assert_eq!(
        (marked.enabled, marked.currency.as_deref()),
        (true, Some("GBp"))
    );
    let history = item(&accepted, id, RefreshItemKind::History);
    assert_eq!(
        (history.status, history.rows_written),
        (RefreshItemStatus::Fetched, 1)
    );
    assert_eq!(
        stored_closes(&state.pool).await,
        [
            (history_day, "GBP".to_owned(), dec!(1)),
            (today(), "GBP".to_owned(), dec!(1)),
            (later, "GBP".to_owned(), dec!(2)),
        ]
    );
    let row = mapping(&state.pool, id).await;
    assert_eq!((row.enabled, row.currency.as_deref()), (true, Some("GBP")));
}

async fn dividend_data(state: &AppState, id: i64) -> StoredDividends {
    dividends::read(
        &state.pool,
        id,
        MarketDataProvider::Yahoo,
        date("2026-01-02"),
        state.clock.today(),
    )
    .await
    .unwrap()
}

fn coverage_ranges(data: &StoredDividends) -> Vec<(NaiveDate, NaiveDate, bool)> {
    data.coverage
        .iter()
        .map(|range| (range.start, range.end, range.valid))
        .collect()
}

#[tokio::test]
async fn refused_subunit_chart_leaves_dividend_events_and_coverage_untouched() {
    let (state, id, price, fx) = fixture("GBP").await;
    push_chart(&price, today(), "GBP", 1, Some(2));
    push_gbp_fx(&fx, today());
    refresh(&state, RefreshMode::Backfill).await;

    let before = dividend_data(&state, id).await;
    assert_eq!(before.events.len(), 1);
    let valid_coverage = coverage_ranges(&before);
    assert_eq!(valid_coverage, [(date("2026-01-02"), today(), true)]);

    let later = today().succ_opt().unwrap();
    let state = state.with_clock(Clock::fixed(later));
    push_chart(&price, later, "GBp", 100, Some(70));
    push_gbp_fx(&fx, later);
    let response = refresh(&state, RefreshMode::Backfill).await;
    let after = dividend_data(&state, id).await;
    assert_eq!(after.events, before.events);
    assert_eq!(
        (response.prices_written, coverage_ranges(&after)),
        (0, valid_coverage)
    );
    assert_refusal(item(&response, id, RefreshItemKind::Price));
}
