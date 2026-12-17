//! The selected period's breakdown through the public gains API.

use super::{assert_available, assert_unavailable, instrument, send, AppState, BASE_CURRENCY};
use crate::clock::Clock;
use crate::db::{fx_rates, prices, provider_symbols};
use crate::providers::{MarketDataProvider::Yahoo, BASE_FX_PROVIDER};
use axum::http::StatusCode;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde_json::{json, Value};

const TODAY: &str = "2026-06-15";
const PRIOR_CLOSE: &str = "2026-06-12";
const FETCHED_AT: &str = "2026-06-15T22:00:00Z";

fn date(value: &str) -> NaiveDate {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").expect("fixture date")
}

async fn state_on(today: &str) -> AppState {
    AppState::for_tests()
        .await
        .with_clock(Clock::fixed(date(today)))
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

async fn post_transaction(state: &AppState, transaction: Value) {
    let (status, body) = send(state, "POST", "/api/transactions", transaction).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

async fn buy_five_on_june_first(state: &AppState, symbol: &'static str) -> Holding {
    let holding = holding(state, symbol, BASE_CURRENCY).await;
    post_transaction(
        state,
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":"2026-06-01",
               "quantity":5,"price":"10","currency":BASE_CURRENCY}),
    )
    .await;
    holding
}

async fn seed_closes(
    state: &AppState,
    holding: &Holding,
    fetched_at: &str,
    closes: &[(&str, Decimal)],
) {
    provider_symbols::upsert(
        &state.pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id: holding.id,
            provider: Yahoo,
            provider_symbol: holding.symbol.to_owned(),
            asset_class: None,
            currency: Some(holding.currency.to_owned()),
            enabled: true,
            created_at: fetched_at.to_owned(),
            updated_at: fetched_at.to_owned(),
        },
    )
    .await
    .expect("enable Yahoo close source");
    for &(day, close) in closes {
        prices::upsert(
            &state.pool,
            &prices::NewPrice {
                instrument_id: holding.id,
                provider: Yahoo,
                provider_symbol: holding.symbol.to_owned(),
                date: date(day),
                close,
                currency: holding.currency.to_owned(),
                fetched_at: fetched_at.to_owned(),
            },
        )
        .await
        .expect("store close");
    }
}

async fn seed_usd_rates(state: &AppState, rates: &[(&str, Decimal)]) {
    for &(day, rate) in rates {
        fx_rates::upsert(
            &state.pool,
            &fx_rates::NewFxRate {
                base: "USD".to_owned(),
                quote: BASE_CURRENCY.to_owned(),
                date: date(day),
                rate,
                provider: BASE_FX_PROVIDER,
                fetched_at: FETCHED_AT.to_owned(),
            },
        )
        .await
        .expect("store USD/SEK rate");
    }
}

async fn rising_holding(state: &AppState, symbol: &'static str) {
    let holding = buy_five_on_june_first(state, symbol).await;
    seed_closes(
        state,
        &holding,
        FETCHED_AT,
        &[(PRIOR_CLOSE, dec!(20)), (TODAY, dec!(22))],
    )
    .await;
}

async fn missing_opening_close(state: &AppState, symbol: &'static str) {
    let holding = buy_five_on_june_first(state, symbol).await;
    seed_closes(state, &holding, FETCHED_AT, &[(TODAY, dec!(30))]).await;
}

async fn gains(state: &AppState, query: &str) -> Value {
    let uri = format!("/api/gains?method=simple&{query}");
    let (status, body) = send(state, "GET", &uri, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}

fn period_waterfall(body: &Value) -> &Value {
    let block = body
        .get("period_waterfall")
        .expect("period_waterfall block absent");
    assert!(
        block.is_object(),
        "period_waterfall block is not an object: {block}"
    );
    block
}

fn amount(value: &Value) -> Decimal {
    assert_eq!(value["status"], "available", "{value}");
    let amount: Decimal = value["value"]
        .as_str()
        .expect("serialized money string")
        .parse()
        .expect("decimal amount");
    assert_eq!(amount.scale(), 2, "{value}");
    amount
}

fn assert_reconciles(block: &Value, totals: &Value) {
    let gain = amount(&block["price_effect_base"])
        + amount(&block["fx_effect_base"])
        + amount(&block["income_base"])
        - amount(&block["brokerage_base"]);
    assert_eq!(amount(&block["total_return_base"]), gain, "P1 total return");
    assert_eq!(
        amount(&block["end_value_base"]),
        amount(&block["start_value_base"]) + amount(&block["bought_base"]) + gain
            - amount(&block["taken_out_base"]),
        "P1 running sum"
    );
    assert_eq!(block["total_return_base"], totals["total_return_base"]);
}

fn assert_unavailable_amounts(block: &Value, reasons: &[&str]) {
    for field in [
        "start_value_base",
        "bought_base",
        "price_effect_base",
        "fx_effect_base",
        "income_base",
        "brokerage_base",
        "taken_out_base",
        "end_value_base",
        "total_return_base",
    ] {
        assert_unavailable(&block[field], reasons);
    }
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn period_breakdown_counts_only_the_selected_period() {
    let state = state_on(TODAY).await;
    rising_holding(&state, "ZZPERIODONLY").await;

    let body = gains(&state, "start_date=2026-06-13&end_date=2026-06-15").await;
    let block = period_waterfall(&body);
    assert_available(&block["start_value_base"], "100.00");
    assert_available(&block["end_value_base"], "110.00");
    assert_available(&block["price_effect_base"], "10.00");
    assert_available(&block["total_return_base"], "10.00");
    assert_reconciles(block, &body["totals"]);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn position_closed_before_the_range_adds_nothing() {
    let state = state_on(TODAY).await;
    let closed = buy_five_on_june_first(&state, "ZZPASTSALE").await;
    post_transaction(
        &state,
        json!({"instrument_id":closed.id,"type":"Sell","trade_date":"2026-06-11",
               "quantity":5,"price":"20","currency":BASE_CURRENCY}),
    )
    .await;

    let closed_only = gains(&state, "period=today&include_closed=true").await;
    let block = period_waterfall(&closed_only);
    assert_unavailable_amounts(block, &[]);
    assert_eq!(block["excluded_rows"], 0);
    assert_available(&closed_only["rows"][0]["total_return_base"], "50.00");

    rising_holding(&state, "ZZSTILLHELD").await;
    let body = gains(&state, "period=today&include_closed=true").await;
    let block = period_waterfall(&body);
    assert_available(&block["total_return_base"], "10.00");
    assert_eq!(block["excluded_rows"], 0);
    assert_reconciles(block, &body["totals"]);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn first_day_purchase_starts_from_zero() {
    let state = state_on(TODAY).await;
    let holding = holding(&state, "ZZFIRSTBUY", BASE_CURRENCY).await;
    post_transaction(
        &state,
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":TODAY,
               "quantity":5,"price":"21","currency":BASE_CURRENCY}),
    )
    .await;
    seed_closes(
        &state,
        &holding,
        FETCHED_AT,
        &[(PRIOR_CLOSE, dec!(20)), (TODAY, dec!(22))],
    )
    .await;

    let body = gains(&state, "period=today").await;
    let block = period_waterfall(&body);
    assert_available(&block["start_value_base"], "0.00");
    assert_available(&block["bought_base"], "105.00");
    assert_available(&block["end_value_base"], "110.00");
    assert_available(&block["total_return_base"], "5.00");
    assert_reconciles(block, &body["totals"]);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn in_period_dividend_is_income_and_is_taken_out() {
    let state = state_on(TODAY).await;
    let holding = buy_five_on_june_first(&state, "ZZPERIODDIV").await;
    post_transaction(
        &state,
        json!({"instrument_id":holding.id,"type":"Dividend","trade_date":TODAY,
               "quantity":5,"dividend_per_share":"5","currency":BASE_CURRENCY}),
    )
    .await;
    seed_closes(
        &state,
        &holding,
        FETCHED_AT,
        &[(PRIOR_CLOSE, dec!(20)), (TODAY, dec!(20))],
    )
    .await;

    let body = gains(&state, "period=today").await;
    let block = period_waterfall(&body);
    assert_available(&block["income_base"], "25.00");
    assert_available(&block["taken_out_base"], "25.00");
    assert_available(&block["total_return_base"], "25.00");
    assert_reconciles(block, &body["totals"]);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn partial_sale_reconciles_start_to_end() {
    let state = state_on(TODAY).await;
    let holding = holding(&state, "ZZPARTIALSALE", "USD").await;
    for transaction in [
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":"2026-06-01",
               "quantity":10,"price":"8","currency":"USD","fx_rate_to_base":"9","brokerage":"11"}),
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":"2026-06-10",
               "quantity":2,"price":"11","currency":"USD","fx_rate_to_base":"10.5","brokerage":"7"}),
        json!({"instrument_id":holding.id,"type":"Sell","trade_date":PRIOR_CLOSE,
               "quantity":4,"price":"12","currency":"USD","fx_rate_to_base":"11","brokerage":"5"}),
    ] {
        post_transaction(&state, transaction).await;
    }
    seed_closes(
        &state,
        &holding,
        FETCHED_AT,
        &[("2026-06-09", dec!(10)), (TODAY, dec!(13))],
    )
    .await;
    seed_usd_rates(
        &state,
        &[
            ("2026-06-09", dec!(10)),
            ("2026-06-10", dec!(10.5)),
            (PRIOR_CLOSE, dec!(11)),
            (TODAY, dec!(12)),
        ],
    )
    .await;

    let body = gains(&state, "start_date=2026-06-10&end_date=2026-06-15").await;
    let block = period_waterfall(&body);
    assert_available(&block["start_value_base"], "1000.00");
    assert_available(&block["bought_base"], "238.00");
    assert_available(&block["price_effect_base"], "360.00");
    assert_available(&block["fx_effect_base"], "185.00");
    assert_available(&block["income_base"], "0.00");
    assert_available(&block["brokerage_base"], "12.00");
    assert_available(&block["taken_out_base"], "523.00");
    assert_available(&block["end_value_base"], "1248.00");
    assert_available(&block["total_return_base"], "533.00");
    assert_reconciles(block, &body["totals"]);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn price_effect_is_gross_of_brokerage() {
    let state = state_on(TODAY).await;
    let holding = holding(&state, "ZZGROSSPRICE", BASE_CURRENCY).await;
    post_transaction(
        &state,
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":TODAY,
               "quantity":5,"price":"20","currency":BASE_CURRENCY,"brokerage":"3"}),
    )
    .await;
    seed_closes(&state, &holding, FETCHED_AT, &[(TODAY, dec!(23))]).await;

    let body = gains(&state, "period=today").await;
    let block = period_waterfall(&body);
    let totals = &body["totals"];
    assert_available(&totals["capital_gain_base"], "12.00");
    assert_available(&block["brokerage_base"], "3.00");
    assert_eq!(
        amount(&block["price_effect_base"]),
        amount(&totals["capital_gain_base"]) + amount(&block["brokerage_base"])
    );
    assert_reconciles(block, totals);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn fractional_cents_are_not_turned_into_activity() {
    let state = state_on(TODAY).await;
    let holding = holding(&state, "ZZFRACTIONAL", BASE_CURRENCY).await;
    post_transaction(
        &state,
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":"2026-06-01",
               "quantity":2,"price":"5","currency":BASE_CURRENCY}),
    )
    .await;
    seed_closes(
        &state,
        &holding,
        FETCHED_AT,
        &[(PRIOR_CLOSE, dec!(5.002)), (TODAY, dec!(5.003))],
    )
    .await;

    let body = gains(&state, "start_date=2026-06-13&end_date=2026-06-15").await;
    let block = period_waterfall(&body);
    // The independently rounded start and end differ by a cent; the exact gain is 0.002.
    assert_available(&block["start_value_base"], "10.00");
    assert_available(&block["end_value_base"], "10.01");
    for field in [
        "bought_base",
        "price_effect_base",
        "fx_effect_base",
        "income_base",
        "brokerage_base",
        "taken_out_base",
        "total_return_base",
    ] {
        assert_available(&block[field], "0.00");
    }
    assert_eq!(
        block["total_return_base"],
        body["totals"]["total_return_base"]
    );
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn breakdown_total_equals_period_total() {
    let state = state_on(TODAY).await;
    let holding = holding(&state, "ZZRANGES", BASE_CURRENCY).await;
    post_transaction(
        &state,
        json!({"instrument_id":holding.id,"type":"Buy","trade_date":"2025-12-29",
               "quantity":5,"price":"10","currency":BASE_CURRENCY}),
    )
    .await;
    seed_closes(
        &state,
        &holding,
        FETCHED_AT,
        &[
            ("2025-12-31", dec!(12)),
            ("2026-06-05", dec!(18)),
            (PRIOR_CLOSE, dec!(20)),
            (TODAY, dec!(22)),
        ],
    )
    .await;

    for (period, expected) in [
        ("today", "10.00"),
        ("7d", "20.00"),
        ("ytd", "50.00"),
        ("all", "60.00"),
    ] {
        let body = gains(&state, &format!("period={period}")).await;
        let block = period_waterfall(&body);
        let totals = &body["totals"];
        assert_available(&block["total_return_base"], expected);
        assert_eq!(block["excluded_rows"], 0, "{period}");
        assert_eq!(block["excluded_rows"], totals["excluded_rows"], "{period}");
        assert_reconciles(block, totals);
    }

    missing_opening_close(&state, "ZZRANGEEXCLUDED").await;
    let body = gains(&state, "period=7d").await;
    let block = period_waterfall(&body);
    let totals = &body["totals"];
    assert_available(&block["total_return_base"], "20.00");
    assert_available(&block["end_value_base"], "110.00");
    assert_eq!(block["excluded_rows"], 1);
    assert_eq!(block["excluded_rows"], totals["excluded_rows"]);
    assert_reconciles(block, totals);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn period_breakdown_is_independent_of_include_closed() {
    let state = state_on(TODAY).await;
    rising_holding(&state, "ZZSHOWOPEN").await;
    let closed = buy_five_on_june_first(&state, "ZZSHOWCLOSED").await;
    seed_closes(&state, &closed, FETCHED_AT, &[(PRIOR_CLOSE, dec!(12))]).await;
    post_transaction(
        &state,
        json!({"instrument_id":closed.id,"type":"Sell","trade_date":TODAY,
               "quantity":5,"price":"15","currency":BASE_CURRENCY}),
    )
    .await;

    let hidden = gains(&state, "period=today").await;
    let block = period_waterfall(&hidden);
    // The open holding gains 10 SEK and the full sale gains 75 - 60 = 15 SEK.
    assert_available(&block["total_return_base"], "25.00");
    assert_available(&block["taken_out_base"], "75.00");
    assert_reconciles(block, &hidden["totals"]);

    let shown = gains(&state, "period=today&include_closed=true").await;
    assert_eq!(block, period_waterfall(&shown));
    assert_eq!(hidden["rows"].as_array().expect("gains rows").len(), 1);
    assert_eq!(shown["rows"].as_array().expect("gains rows").len(), 2);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn all_range_reduces_to_lifetime() {
    let state = state_on(TODAY).await;
    let open = holding(&state, "ZZALLUSD", "USD").await;
    let closed = holding(&state, "ZZALLSEK", BASE_CURRENCY).await;
    for transaction in [
        json!({"instrument_id":open.id,"type":"Buy","trade_date":"2026-06-01",
               "quantity":10,"price":"10","currency":"USD","fx_rate_to_base":"10","brokerage":"10"}),
        json!({"instrument_id":open.id,"type":"Sell","trade_date":"2026-06-10",
               "quantity":4,"price":"14","currency":"USD","fx_rate_to_base":"11","brokerage":"6"}),
        json!({"instrument_id":open.id,"type":"Dividend","trade_date":"2026-06-11",
               "quantity":6,"dividend_per_share":"0.50","currency":"USD","fx_rate_to_base":"11"}),
        json!({"instrument_id":closed.id,"type":"Buy","trade_date":"2026-06-03",
               "quantity":5,"price":"20","currency":BASE_CURRENCY,"brokerage":"2"}),
        json!({"instrument_id":closed.id,"type":"Sell","trade_date":PRIOR_CLOSE,
               "quantity":5,"price":"24","currency":BASE_CURRENCY,"brokerage":"3"}),
    ] {
        post_transaction(&state, transaction).await;
    }
    seed_closes(
        &state,
        &open,
        FETCHED_AT,
        &[("2026-06-01", dec!(10)), (TODAY, dec!(15))],
    )
    .await;
    seed_usd_rates(
        &state,
        &[
            ("2026-06-01", dec!(10)),
            ("2026-06-10", dec!(11)),
            ("2026-06-11", dec!(11)),
            (TODAY, dec!(12)),
        ],
    )
    .await;

    let body = gains(&state, "period=all&include_closed=true").await;
    let block = period_waterfall(&body);
    let totals = &body["totals"];
    assert_eq!(block["excluded_rows"], 0);
    assert_eq!(totals["excluded_rows"], 0);
    assert_available(&block["start_value_base"], "0.00");
    assert_available(&block["total_return_base"], "728.00");
    assert_reconciles(block, totals);

    let rows = body["rows"].as_array().expect("gains rows");
    assert_eq!(rows.len(), 2);
    let lifetime_total: Decimal = rows
        .iter()
        .map(|row| amount(&row["total_return_base"]))
        .sum();
    let period_total = amount(&block["total_return_base"]);
    let tolerance = dec!(0.01) * Decimal::from(rows.len());
    assert!(
        (period_total - lifetime_total).abs() <= tolerance,
        "All total {period_total}, sum of lifetime rows {lifetime_total}"
    );
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn breakdown_uses_executed_flows_under_a_split() {
    let state = state_on("2026-08-04").await;
    let holding = buy_five_on_june_first(&state, "ZZEXECUTEDSPLIT").await;
    post_transaction(
        &state,
        json!({"instrument_id":holding.id,"type":"Split","trade_date":"2026-08-01","quantity":5}),
    )
    .await;
    // Yahoo fetched these June closes after the August split, on the ten-share scale.
    seed_closes(
        &state,
        &holding,
        "2026-08-03T22:00:00Z",
        &[
            ("2026-05-29", dec!(5)),
            ("2026-06-01", dec!(5)),
            ("2026-06-30", dec!(6)),
        ],
    )
    .await;

    let body = gains(&state, "start_date=2026-06-01&end_date=2026-06-30").await;
    let block = period_waterfall(&body);
    assert_available(&block["bought_base"], "50.00");
    assert_available(&block["total_return_base"], "10.00");
    assert_reconciles(block, &body["totals"]);
}

#[tokio::test]
#[ignore = "fixed by the period breakdown"]
async fn all_excluded_breakdown_still_counts_exclusions() {
    let state = state_on(TODAY).await;
    missing_opening_close(&state, "ZZALLEXCLUDED").await;

    let body = gains(&state, "period=today").await;
    let block = period_waterfall(&body);
    assert_eq!(block["excluded_rows"], 1);
    assert_eq!(block["excluded_rows"], body["totals"]["excluded_rows"]);
    assert_unavailable_amounts(block, &["missing_start_price"]);
    assert_eq!(
        block["total_return_base"],
        body["totals"]["total_return_base"]
    );
}
