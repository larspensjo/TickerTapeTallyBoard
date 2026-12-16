//! Opening and closing observations through the public gains and value-history APIs.

use super::{assert_available, assert_unavailable, instrument, send, AppState, BASE_CURRENCY};
use crate::clock::Clock;
use crate::db::{fx_rates, prices, provider_symbols};
use crate::providers::{MarketDataProvider, BASE_FX_PROVIDER};
use axum::http::StatusCode;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde_json::{json, Value};

const FRIDAY: u32 = 12;
const MONDAY: u32 = 15;
const FETCHED_AT: &str = "2026-06-15T22:00:00Z";
const TODAY_GAINS: &str = "/api/gains?period=today&method=simple";
const WEEK_GAINS: &str = "/api/gains?period=7d&method=simple";

fn june(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 6, day).expect("fixture date")
}

async fn monday_state() -> AppState {
    AppState::for_tests()
        .await
        .with_clock(Clock::fixed(june(MONDAY)))
}

struct Holding {
    id: i64,
    symbol: &'static str,
    currency: &'static str,
}

async fn holding(state: &AppState, symbol: &'static str, currency: &'static str) -> Holding {
    let exchange = if currency == BASE_CURRENCY {
        "STO"
    } else {
        "NASDAQ"
    };
    Holding {
        id: instrument(state, symbol, exchange, currency).await,
        symbol,
        currency,
    }
}

async fn held_before_period(
    state: &AppState,
    symbol: &'static str,
    currency: &'static str,
) -> Holding {
    let holding = holding(state, symbol, currency).await;
    let fx = if currency == BASE_CURRENCY { "1" } else { "10" };
    post_transaction(
        state,
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":"2026-06-01",
               "quantity":5,"price":"10","currency":currency,"fx_rate_to_base":fx}),
    )
    .await;
    holding
}

async fn post_transaction(state: &AppState, transaction: Value) {
    let (status, body) = send(state, "POST", "/api/transactions", transaction).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

async fn monday_dividend(state: &AppState, holding: &Holding) {
    post_transaction(
        state,
        json!({"instrument_id":holding.id,"type":"Dividend","trade_date":"2026-06-15",
               "quantity":5,"dividend_per_share":"5","currency":holding.currency}),
    )
    .await;
}

async fn seed_closes(
    state: &AppState,
    holding: &Holding,
    provider: MarketDataProvider,
    fetched_at: &str,
    closes: &[(u32, Decimal)],
) {
    provider_symbols::upsert(
        &state.pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id: holding.id,
            provider,
            provider_symbol: holding.symbol.to_owned(),
            asset_class: None,
            currency: Some(holding.currency.to_owned()),
            enabled: true,
            created_at: fetched_at.to_owned(),
            updated_at: fetched_at.to_owned(),
        },
    )
    .await
    .expect("enable close source");
    for &(day, close) in closes {
        prices::upsert(
            &state.pool,
            &prices::NewPrice {
                instrument_id: holding.id,
                provider,
                provider_symbol: holding.symbol.to_owned(),
                date: june(day),
                close,
                currency: holding.currency.to_owned(),
                fetched_at: fetched_at.to_owned(),
            },
        )
        .await
        .expect("store close");
    }
}

async fn seed_usd_rates(state: &AppState, rates: &[(u32, Decimal)]) {
    for &(day, rate) in rates {
        fx_rates::upsert(
            &state.pool,
            &fx_rates::NewFxRate {
                base: "USD".to_owned(),
                quote: BASE_CURRENCY.to_owned(),
                date: june(day),
                rate,
                provider: BASE_FX_PROVIDER,
                fetched_at: FETCHED_AT.to_owned(),
            },
        )
        .await
        .expect("store USD/SEK rate");
    }
}

async fn friday_and_monday_closes(state: &AppState, holding: &Holding) {
    seed_closes(
        state,
        holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(FRIDAY, dec!(20)), (MONDAY, dec!(22))],
    )
    .await;
}

async fn no_opening_close_with_dividend(state: &AppState) {
    let holding = held_before_period(state, "ZZBOUNDINCOME", BASE_CURRENCY).await;
    seed_closes(
        state,
        &holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(8, dec!(20)), (MONDAY, dec!(22))],
    )
    .await;
    monday_dividend(state, &holding).await;
}

async fn source_change(state: &AppState, opening_day: u32) -> Holding {
    let holding = held_before_period(state, "ZZBOUNDSOURCE", BASE_CURRENCY).await;
    seed_closes(
        state,
        &holding,
        MarketDataProvider::NasdaqNordic,
        FETCHED_AT,
        &[(opening_day, dec!(20))],
    )
    .await;
    seed_closes(
        state,
        &holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(MONDAY, dec!(22))],
    )
    .await;
    holding
}

async fn get(state: &AppState, uri: &str) -> Value {
    let (status, body) = send(state, "GET", uri, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}

#[tokio::test]
#[ignore = "fixed by a strictly earlier opening close"]
async fn today_on_a_monday_measures_from_fridays_close() {
    let state = monday_state().await;
    let holding = held_before_period(&state, "ZZBOUNDSEK", BASE_CURRENCY).await;
    friday_and_monday_closes(&state, &holding).await;

    let body = get(&state, TODAY_GAINS).await;
    let totals = &body["totals"];
    assert_available(&totals["total_return_base"], "10.00");
    assert_available(&totals["capital_gain_base"], "10.00");
    assert_available(&totals["total_return_percent"], "10.00");
}

#[tokio::test]
#[ignore = "fixed by a strictly earlier opening close"]
async fn today_amount_is_reported_whatever_the_method() {
    let state = monday_state().await;
    let holding = held_before_period(&state, "ZZBOUNDSEK", BASE_CURRENCY).await;
    friday_and_monday_closes(&state, &holding).await;

    let xirr = get(&state, "/api/gains?period=today&method=xirr").await;
    let dietz = get(&state, "/api/gains?period=today&method=modified_dietz").await;
    let expected = json!({"status": "available", "value": "10.00"});
    assert_eq!(
        [
            &xirr["totals"]["total_return_base"],
            &dietz["totals"]["total_return_base"],
        ],
        [&expected, &expected],
        "Today amounts for XIRR and Modified Dietz"
    );
}

#[tokio::test]
async fn today_without_a_close_today_shows_no_price_movement() {
    let state = monday_state().await;
    let holding = held_before_period(&state, "ZZBOUNDSEK", BASE_CURRENCY).await;
    seed_closes(
        &state,
        &holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(11, dec!(19)), (FRIDAY, dec!(20))],
    )
    .await;

    let body = get(&state, TODAY_GAINS).await;
    assert_available(&body["totals"]["total_return_base"], "0.00");
    assert_eq!(body["totals"]["excluded_rows"], 0);
    assert_available(&body["summary"]["day_change_base"], "5.00");

    // Both end lookups carry Friday into Monday. A range ending on Friday
    // distinguishes inclusive closing from strictly-before closing.
    seed_closes(
        &state,
        &holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(10, dec!(19))],
    )
    .await;
    let friday = get(
        &state,
        "/api/gains?start_date=2026-06-11&end_date=2026-06-12&method=simple",
    )
    .await;
    assert_available(&friday["totals"]["total_return_base"], "5.00");
}

#[tokio::test]
#[ignore = "fixed by a strictly earlier opening exchange rate"]
async fn todays_rate_moves_today_without_a_new_close() {
    let state = monday_state().await;
    let holding = held_before_period(&state, "ZZBOUNDUSD", "USD").await;
    seed_closes(
        &state,
        &holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(FRIDAY, dec!(20))],
    )
    .await;
    seed_usd_rates(&state, &[(FRIDAY, dec!(10)), (MONDAY, dec!(11))]).await;

    let body = get(&state, TODAY_GAINS).await;
    assert_available(&body["totals"]["currency_gain_base"], "100.00");
    assert_available(&body["totals"]["capital_gain_base"], "0.00");
}

#[tokio::test]
#[ignore = "fixed by measuring today's close while carrying forward the last exchange rate"]
async fn today_before_todays_rate_has_no_currency_effect() {
    let state = monday_state().await;
    let holding = held_before_period(&state, "ZZBOUNDUSD", "USD").await;
    friday_and_monday_closes(&state, &holding).await;
    seed_usd_rates(&state, &[(11, dec!(10)), (FRIDAY, dec!(11))]).await;

    let body = get(&state, TODAY_GAINS).await;
    assert_available(&body["totals"]["total_return_base"], "110.00");
    assert_available(&body["totals"]["currency_gain_base"], "0.00");
    assert_available(&body["totals"]["capital_gain_base"], "110.00");
}

#[tokio::test]
#[ignore = "fixed by a strictly earlier opening close"]
async fn bounded_range_includes_its_first_days_move() {
    let state = monday_state().await;
    let holding = held_before_period(&state, "ZZBOUNDSEK", BASE_CURRENCY).await;
    seed_closes(
        &state,
        &holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(5, dec!(20)), (8, dec!(21)), (MONDAY, dec!(22))],
    )
    .await;

    let body = get(&state, WEEK_GAINS).await;
    assert_eq!(body["report_period"]["start_date"], "2026-06-08");
    assert_available(&body["totals"]["total_return_base"], "10.00");
}

#[tokio::test]
#[ignore = "fixed by excluding holdings with no close before the period"]
async fn missing_opening_observation_is_unavailable_not_zero() {
    let state = monday_state().await;
    no_opening_close_with_dividend(&state).await;

    // Also pins the exclusion for the fixture used by the row-income guard.
    let only_missing = get(&state, WEEK_GAINS).await;
    assert_eq!(only_missing["totals"]["excluded_rows"], 1);
    assert_unavailable(
        &only_missing["totals"]["total_return_base"],
        &["missing_start_price"],
    );

    let priced = held_before_period(&state, "ZZBOUNDPRICED", BASE_CURRENCY).await;
    seed_closes(
        &state,
        &priced,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(5, dec!(18)), (MONDAY, dec!(22))],
    )
    .await;

    let body = get(&state, WEEK_GAINS).await;
    assert_eq!(body["totals"]["excluded_rows"], 1);
    assert_available(&body["totals"]["total_return_base"], "20.00");
    assert_available(&body["totals"]["income_base"], "0.00");
}

#[tokio::test]
#[ignore = "fixed by excluding holdings with no exchange rate before the period"]
async fn missing_opening_rate_is_unavailable_not_zero() {
    let state = monday_state().await;
    let holding = held_before_period(&state, "ZZBOUNDUSD", "USD").await;
    seed_closes(
        &state,
        &holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[(5, dec!(20)), (MONDAY, dec!(22))],
    )
    .await;
    seed_usd_rates(&state, &[(8, dec!(10)), (MONDAY, dec!(11))]).await;

    let body = get(&state, WEEK_GAINS).await;
    assert_eq!(body["totals"]["excluded_rows"], 1);
    assert_unavailable(&body["totals"]["total_return_base"], &["missing_start_fx"]);
}

#[tokio::test]
async fn period_exclusion_keeps_row_income_and_lifetime_total() {
    let state = monday_state().await;
    no_opening_close_with_dividend(&state).await;

    let body = get(&state, WEEK_GAINS).await;
    let row = &body["rows"][0];
    assert_available(&row["income_base"], "25.00");
    assert_available(&row["total_return_base"], "85.00");
    assert_available(&row["total_return_percent"], "170.00");
}

#[tokio::test]
async fn one_day_source_mismatch_keeps_row_income() {
    let state = monday_state().await;
    let holding = source_change(&state, FRIDAY).await;
    monday_dividend(&state, &holding).await;

    let body = get(&state, TODAY_GAINS).await;
    assert_available(&body["rows"][0]["income_base"], "25.00");
}

#[tokio::test]
async fn first_day_purchase_is_a_flow_from_an_empty_opening() {
    let state = monday_state().await;
    let holding = holding(&state, "ZZBOUNDFIRST", BASE_CURRENCY).await;
    post_transaction(
        &state,
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":"2026-06-15",
               "quantity":5,"price":"21","currency":BASE_CURRENCY}),
    )
    .await;
    friday_and_monday_closes(&state, &holding).await;

    let body = get(&state, TODAY_GAINS).await;
    assert_available(&body["totals"]["total_return_base"], "5.00");
    assert_available(&body["totals"]["total_return_percent"], "4.76");
}

#[tokio::test]
#[ignore = "fixed by strictly earlier opening observations"]
async fn today_equals_day_change_under_matching_observations() {
    let state = monday_state().await;
    let sek = held_before_period(&state, "ZZBOUNDSEK", BASE_CURRENCY).await;
    let usd = held_before_period(&state, "ZZBOUNDUSD", "USD").await;
    friday_and_monday_closes(&state, &sek).await;
    friday_and_monday_closes(&state, &usd).await;
    seed_usd_rates(&state, &[(FRIDAY, dec!(10)), (MONDAY, dec!(11))]).await;

    let body = get(&state, TODAY_GAINS).await;
    assert_eq!(body["totals"]["excluded_rows"], 0);
    assert_eq!(body["summary"]["excluded_rows"], 0);
    assert_available(&body["summary"]["day_change_base"], "220.00");
    assert_eq!(
        body["totals"]["total_return_base"],
        body["summary"]["day_change_base"]
    );
}

#[tokio::test]
#[ignore = "fixed by excluding different close sources in a one-day period"]
async fn today_across_two_sources_is_excluded_like_day_change() {
    let state = monday_state().await;
    let holding = source_change(&state, FRIDAY).await;

    let body = get(&state, TODAY_GAINS).await;
    assert_source_mismatch_exclusion(&body);

    // A dividend must not make the mismatched holding eligible for period totals.
    monday_dividend(&state, &holding).await;
    let with_dividend = get(&state, TODAY_GAINS).await;
    assert_source_mismatch_exclusion(&with_dividend);
}

fn assert_source_mismatch_exclusion(body: &Value) {
    let reasons = &["previous_close_source_mismatch"];
    assert_unavailable(&body["rows"][0]["day_change_base"], reasons);
    assert_eq!(body["totals"]["excluded_rows"], 1);
    assert_unavailable(&body["totals"]["total_return_base"], reasons);
}

#[tokio::test]
async fn longer_ranges_accept_a_source_change() {
    let state = monday_state().await;
    source_change(&state, 5).await;

    let body = get(&state, WEEK_GAINS).await;
    assert_eq!(body["totals"]["excluded_rows"], 0);
    assert_available(&body["totals"]["total_return_base"], "10.00");
}

#[tokio::test]
#[ignore = "fixed by using the same opening anchor as the chart"]
async fn gain_chart_and_period_total_agree_for_complete_single_source_data() {
    const START: &str = "2026-06-10";
    const END: &str = "2026-06-15";
    let state = monday_state().await;
    let holding = held_before_period(&state, "ZZBOUNDCHART", "USD").await;
    for transaction in [
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":START,
               "quantity":2,"price":"21","currency":"USD","fx_rate_to_base":"10"}),
        json!({"instrument_id":holding.id,"type":"Sell","trade_date":"2026-06-11",
               "quantity":1,"price":"22","currency":"USD","fx_rate_to_base":"10"}),
        json!({"instrument_id":holding.id,"type":"Dividend","trade_date":"2026-06-12",
               "quantity":6,"dividend_per_share":"1","currency":"USD","fx_rate_to_base":"10"}),
    ] {
        post_transaction(&state, transaction).await;
    }
    seed_closes(
        &state,
        &holding,
        MarketDataProvider::Yahoo,
        FETCHED_AT,
        &[
            (9, dec!(20)),
            (10, dec!(21)),
            (11, dec!(22)),
            (FRIDAY, dec!(23)),
            (MONDAY, dec!(24)),
        ],
    )
    .await;
    seed_usd_rates(
        &state,
        &[
            (9, dec!(10)),
            (10, dec!(10)),
            (11, dec!(10)),
            (FRIDAY, dec!(10)),
            (MONDAY, dec!(11)),
        ],
    )
    .await;

    let history = get(&state, &format!("/api/portfolio/value-history?to={END}")).await;
    let points = history["points"].as_array().expect("value-history points");
    let opening = points
        .iter()
        .rfind(|point| point["date"].as_str().expect("point date") < START)
        .expect("point strictly before the period");
    let end = points
        .iter()
        .find(|point| point["date"] == END)
        .expect("point on the last day");
    assert_eq!(opening["date"], "2026-06-09");
    assert_eq!(opening["incomplete"], false);
    assert_eq!(end["incomplete"], false);
    let gain_at = |point: &Value| money(&point["value_base"]) - money(&point["invested_base"]);
    let chart_gain = gain_at(end) - gain_at(opening);
    assert_eq!(chart_gain, dec!(384));

    let gains = get(
        &state,
        &format!("/api/gains?start_date={START}&end_date={END}&method=simple"),
    )
    .await;
    let totals = &gains["totals"];
    assert_eq!(totals["excluded_rows"], 0);
    assert_available(&totals["income_base"], "60.00");
    let gain_ex_income =
        money(&totals["total_return_base"]["value"]) - money(&totals["income_base"]["value"]);
    assert!(
        (chart_gain - gain_ex_income).abs() <= dec!(0.02),
        "value-history gain {chart_gain}, period gain excluding income {gain_ex_income}"
    );
}

fn money(value: &Value) -> Decimal {
    value
        .as_str()
        .expect("money string")
        .parse()
        .expect("decimal amount")
}
