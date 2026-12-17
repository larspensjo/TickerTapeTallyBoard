//! Gains with closes restated for a split after the report period.

use super::{assert_available, instrument, send, AppState, BASE_CURRENCY};
use crate::clock::Clock;
use crate::db::{fx_rates, prices, provider_symbols};
use crate::providers::{MarketDataProvider, BASE_FX_PROVIDER};
use axum::http::StatusCode;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde_json::{json, Value};

const FETCHED_AT: &str = "2026-08-03T22:00:00Z";

/// June's percent for a buy on 1 June worth 20% more on 30 June. The period's clock starts
/// the day before the first day (31 May), so the buy sits one day into the 30-day period: money-
/// weighted is 1.2^(30/29) − 1 and Modified Dietz is 0.2 / (29/30). A later split must not
/// move any of them.
fn june_percent(method: &str) -> &'static str {
    match method {
        "simple" => "20.00",
        "modified_dietz" => "20.69",
        "xirr" => "20.76",
        other => panic!("unexpected method {other}"),
    }
}

struct Holding {
    id: i64,
    symbol: &'static str,
    currency: &'static str,
}

fn date(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("fixture date")
}

async fn state_after_split() -> AppState {
    AppState::for_tests()
        .await
        .with_clock(Clock::fixed(date(8, 4)))
}

async fn post_transaction(state: &AppState, transaction: Value) {
    let (status, body) = send(state, "POST", "/api/transactions", transaction).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

async fn buy_on_june_first(
    state: &AppState,
    symbol: &'static str,
    currency: &'static str,
    quantity: i64,
) -> Holding {
    let (exchange, fx) = if currency == BASE_CURRENCY {
        ("STO", "1")
    } else {
        ("NASDAQ", "10")
    };
    let id = instrument(state, symbol, exchange, currency).await;
    post_transaction(
        state,
        json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
               "quantity":quantity,"price":"10","currency":currency,"fx_rate_to_base":fx}),
    )
    .await;
    Holding {
        id,
        symbol,
        currency,
    }
}

async fn post_later_split(state: &AppState, holding: &Holding, delta: i64) {
    post_transaction(
        state,
        json!({"instrument_id":holding.id,"type":"Split","trade_date":"2026-08-01",
               "quantity":delta}),
    )
    .await;
}

async fn seed_adjusted_closes(
    state: &AppState,
    holding: &Holding,
    first_close: Decimal,
    end_close: Decimal,
) {
    let provider = MarketDataProvider::Yahoo;
    provider_symbols::upsert(
        &state.pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id: holding.id,
            provider,
            provider_symbol: holding.symbol.to_owned(),
            asset_class: None,
            currency: Some(holding.currency.to_owned()),
            enabled: true,
            created_at: FETCHED_AT.to_owned(),
            updated_at: FETCHED_AT.to_owned(),
        },
    )
    .await
    .expect("enable adjusted close source");

    // Include the Friday before the reporting period as the prior observation.
    for (date, close) in [
        (date(5, 29), first_close),
        (date(6, 1), first_close),
        (date(6, 30), end_close),
    ] {
        prices::upsert(
            &state.pool,
            &prices::NewPrice {
                instrument_id: holding.id,
                provider,
                provider_symbol: holding.symbol.to_owned(),
                date,
                close,
                currency: holding.currency.to_owned(),
                fetched_at: FETCHED_AT.to_owned(),
            },
        )
        .await
        .expect("store adjusted close");
    }
}

async fn seed_usd_rates(state: &AppState) {
    for date in [date(5, 29), date(6, 1), date(6, 30)] {
        fx_rates::upsert(
            &state.pool,
            &fx_rates::NewFxRate {
                base: "USD".to_owned(),
                quote: BASE_CURRENCY.to_owned(),
                date,
                rate: dec!(10),
                provider: BASE_FX_PROVIDER,
                fetched_at: FETCHED_AT.to_owned(),
            },
        )
        .await
        .expect("store USD/SEK rate");
    }
}

async fn june_gains(state: &AppState, method: &str) -> Value {
    let uri = format!("/api/gains?start_date=2026-06-01&end_date=2026-06-30&method={method}");
    let (status, body) = send(state, "GET", &uri, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{method}: {body}");
    body
}

async fn five_shares_with_a_later_split() -> AppState {
    let state = state_after_split().await;
    let holding = buy_on_june_first(&state, "ZZSPLITGAIN", BASE_CURRENCY, 5).await;
    post_later_split(&state, &holding, 5).await;
    seed_adjusted_closes(&state, &holding, dec!(5), dec!(6)).await;
    state
}

#[tokio::test]
async fn post_period_split_keeps_a_gain_for_every_method() {
    let state = five_shares_with_a_later_split().await;

    for method in ["simple", "modified_dietz", "xirr"] {
        let body = june_gains(&state, method).await;
        assert_available(&body["totals"]["total_return_base"], "10.00");
        assert_available(&body["summary"]["market_value_base"], "60.00");
        // Both closes are on the adjusted scale: 10 shares × (6 − 5).
        assert_available(&body["summary"]["day_change_base"], "10.00");
        assert_available(
            &body["totals"]["total_return_percent"],
            june_percent(method),
        );
    }
}

#[tokio::test]
async fn money_weighted_percent_is_already_right_under_a_later_split() {
    let state = five_shares_with_a_later_split().await;

    let body = june_gains(&state, "xirr").await;
    assert_available(
        &body["totals"]["total_return_percent"],
        june_percent("xirr"),
    );
}

#[tokio::test]
async fn post_period_split_with_a_partial_sale() {
    let state = state_after_split().await;
    let holding = buy_on_june_first(&state, "ZZSPLITSALE", BASE_CURRENCY, 10).await;
    post_transaction(
        &state,
        json!({"instrument_id":holding.id,"type":"Sell","trade_date":"2026-06-15",
               "quantity":4,"price":"11","currency":BASE_CURRENCY}),
    )
    .await;
    post_later_split(&state, &holding, 6).await;
    seed_adjusted_closes(&state, &holding, dec!(5), dec!(6)).await;

    let body = june_gains(&state, "simple").await;
    assert_available(&body["totals"]["total_return_base"], "16.00");
    assert_available(&body["totals"]["total_return_percent"], "16.00");
    assert_available(&body["summary"]["market_value_base"], "72.00");
}

#[tokio::test]
async fn post_period_reverse_split() {
    let state = state_after_split().await;
    let holding = buy_on_june_first(&state, "ZZSPLITREVERSE", BASE_CURRENCY, 10).await;
    post_later_split(&state, &holding, -5).await;
    seed_adjusted_closes(&state, &holding, dec!(20), dec!(24)).await;

    let body = june_gains(&state, "simple").await;
    assert_available(&body["totals"]["total_return_base"], "20.00");
    assert_available(&body["totals"]["total_return_percent"], "20.00");
    assert_available(&body["summary"]["market_value_base"], "120.00");
}

#[tokio::test]
async fn split_neutrality_regression_is_real() {
    let state = state_after_split().await;
    let holding = buy_on_june_first(&state, "ZZSPLITUSD", "USD", 100).await;
    post_later_split(&state, &holding, 100).await;
    seed_adjusted_closes(&state, &holding, dec!(5), dec!(6)).await;
    seed_usd_rates(&state).await;

    for method in ["modified_dietz", "simple", "xirr"] {
        let body = june_gains(&state, method).await;
        assert_available(
            &body["totals"]["total_return_percent"],
            june_percent(method),
        );
        assert_available(&body["totals"]["total_return_base"], "2000.00");
    }
}
