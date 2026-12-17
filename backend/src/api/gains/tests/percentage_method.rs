//! Percentage method behavior and regression fixtures.
use super::*;
use rust_decimal_macros::dec;
use serde_json::json;

#[tokio::test]
async fn gains_all_mode_uses_one_report_start_for_row_denominators() {
    let state = AppState::for_tests().await;
    let early_id = instrument(&state, "EARLY", "STO", BASE_CURRENCY).await;
    let later_id = instrument(&state, "LATER", "STO", BASE_CURRENCY).await;

    send(
        &state,
        "POST",
        "/api/transactions",
        json!({"instrument_id":early_id,"type":"Buy","trade_date":"2026-01-01",
               "quantity":100,"price":"10","currency":BASE_CURRENCY}),
    )
    .await;
    send(
        &state,
        "POST",
        "/api/transactions",
        json!({"instrument_id":later_id,"type":"Buy","trade_date":"2026-06-01",
               "quantity":100,"price":"10","currency":BASE_CURRENCY}),
    )
    .await;

    seed_sek_prices(&state, early_id, "EARLY").await;
    seed_sek_prices(&state, later_id, "LATER").await;

    let (status, body) = send(&state, "GET", "/api/gains?end_date=2026-06-30", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["report_period"]["start_date"], "2026-01-01");

    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);
    let early_row = rows
        .iter()
        .find(|row| row["instrument"]["symbol"] == "EARLY")
        .expect("early row");
    let later_row = rows
        .iter()
        .find(|row| row["instrument"]["symbol"] == "LATER")
        .expect("later row");

    // Both rows share the same report_start_date regardless of when each was first bought.
    assert_eq!(early_row["performance_start_date"], "2026-01-01");
    assert_eq!(later_row["performance_start_date"], "2026-01-01");
    // performance_denominator_base = cost_basis_base; SEK buys with no fx_rate_to_base read as rate 1.
    assert_available_status(&early_row["performance_denominator_base"]);
    assert_available_status(&later_row["performance_denominator_base"]);
}

async fn seed_june_fixture(state: &AppState) -> i64 {
    let instrument_id = instrument(state, "MSFT", "NASDAQ", "USD").await;
    send(
        state,
        "POST",
        "/api/transactions",
        json!({"instrument_id":instrument_id,"type":"Buy","trade_date":"2026-01-01",
               "quantity":100,"price":"10","currency":"USD","fx_rate_to_base":"10"}),
    )
    .await;
    let fetched_at = crate::import::now_iso8601();
    let opening_date = chrono::NaiveDate::from_ymd_opt(2026, 5, 29).unwrap();
    for (date, close) in [
        (opening_date, dec!(10)),
        (
            chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(),
            dec!(10),
        ),
        (
            chrono::NaiveDate::from_ymd_opt(2026, 6, 30).unwrap(),
            dec!(12),
        ),
    ] {
        prices::upsert(
            &state.pool,
            &prices::NewPrice {
                instrument_id,
                provider: PRICE_PROVIDER_PRECEDENCE[0],
                provider_symbol: "MSFT".to_owned(),
                date,
                close,
                currency: "USD".to_owned(),
                fetched_at: fetched_at.clone(),
            },
        )
        .await
        .unwrap();
    }
    for date in [
        opening_date,
        chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(),
        chrono::NaiveDate::from_ymd_opt(2026, 6, 30).unwrap(),
    ] {
        fx_rates::upsert(
            &state.pool,
            &fx_rates::NewFxRate {
                base: "USD".to_owned(),
                quote: BASE_CURRENCY.to_owned(),
                date,
                rate: dec!(10),
                provider: BASE_FX_PROVIDER,
                fetched_at: fetched_at.clone(),
            },
        )
        .await
        .unwrap();
    }
    provider_symbols::upsert(
        &state.pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id,
            provider: PRICE_PROVIDER_PRECEDENCE[0],
            provider_symbol: "MSFT".to_owned(),
            asset_class: None,
            currency: Some("USD".to_owned()),
            enabled: true,
            created_at: fetched_at.clone(),
            updated_at: fetched_at,
        },
    )
    .await
    .unwrap();
    instrument_id
}

#[tokio::test]
async fn gains_with_date_range_selectable_method() {
    let state = AppState::for_tests().await;
    seed_june_fixture(&state).await;

    // Default XIRR: opening value 10000 and end value 12000 with no in-period flows.
    let (_, body) = send(
        &state,
        "GET",
        "/api/gains?start_date=2026-06-01&end_date=2026-06-30",
        json!({}),
    )
    .await;
    assert_eq!(body["percentage_method"], "money_weighted");
    assert_available(&body["totals"]["total_return_percent"], "20.00");

    // Simple: 2000 / (10000 + 0) = 20.00%.
    let (_, s) = send(
        &state,
        "GET",
        "/api/gains?start_date=2026-06-01&end_date=2026-06-30&method=simple",
        json!({}),
    )
    .await;
    assert_eq!(s["percentage_method"], "simple");
    assert_available(&s["totals"]["total_return_percent"], "20.00");

    // modified_dietz still available (legacy path retained)
    let (_, md) = send(
        &state,
        "GET",
        "/api/gains?start_date=2026-06-01&end_date=2026-06-30&method=modified_dietz",
        json!({}),
    )
    .await;
    assert_eq!(md["percentage_method"], "modified_dietz");
    assert_available_status(&md["totals"]["total_return_percent"]);

    // unknown method -> 400
    let (st, _) = send(&state, "GET", "/api/gains?method=bogus", json!({})).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn gains_xirr_zero_total_return_with_nonzero_components() {
    // Capital gain and currency gain offset each other to zero total return.
    // Components must be unavailable (ZeroOrInvalidPerformanceDenominator), not "0.00".
    // total_return_percent must be "0.00".
    let state = AppState::for_tests().await;
    let instrument_id = instrument(&state, "MSFT", "NASDAQ", "USD").await;

    send(
        &state,
        "POST",
        "/api/transactions",
        json!({"instrument_id":instrument_id,"type":"Buy","trade_date":"2026-06-01",
               "quantity":100,"price":"10","currency":"USD","fx_rate_to_base":"10"}),
    )
    .await;

    // end_mv = 100 * 10 (price) * 10 (FX) = 10000; begin_mv = 0; net_flows = 10000
    // total_return = 0; capital_gain = (10-10)*100*10 = 0 + fx contribution = (10-10)*100*10 - 10000 + 10000 = 0
    // Actually set price drop to $9 and FX rise such that total_return = 0:
    // end_mv = 100 * 9 * (10000/9/100) = 10000 — but that is hard to engineer exactly.
    // Easier: SEK instrument, buy at 10, end at 10 → total=0, capital=0, currency=0 → all zero → returns "0.00".
    // For the interesting case (nonzero components, zero total), use FX gain offsetting price loss:
    // 100 shares, buy price $10, FX 10 → begin_mv=0, net_flows=10000
    // end price $8, end FX 12.5 → end_mv = 100*8*12.5 = 10000 → total_return = 0
    // capital = (100*8 - 100*10)*12.5 - 0 = -200*12.5 = -2500
    // currency = total - capital = 0 - (-2500) = 2500

    let fetched_at = crate::import::now_iso8601();
    for (date, close) in [
        (
            chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(),
            dec!(10),
        ),
        (
            chrono::NaiveDate::from_ymd_opt(2026, 6, 30).unwrap(),
            dec!(8),
        ),
    ] {
        prices::upsert(
            &state.pool,
            &prices::NewPrice {
                instrument_id,
                provider: PRICE_PROVIDER_PRECEDENCE[0],
                provider_symbol: "MSFT".to_owned(),
                date,
                close,
                currency: "USD".to_owned(),
                fetched_at: fetched_at.clone(),
            },
        )
        .await
        .unwrap();
    }
    for (date, rate) in [
        (
            chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(),
            dec!(10),
        ),
        (
            chrono::NaiveDate::from_ymd_opt(2026, 6, 30).unwrap(),
            dec!(12.5),
        ),
    ] {
        fx_rates::upsert(
            &state.pool,
            &fx_rates::NewFxRate {
                base: "USD".to_owned(),
                quote: BASE_CURRENCY.to_owned(),
                date,
                rate,
                provider: BASE_FX_PROVIDER,
                fetched_at: fetched_at.clone(),
            },
        )
        .await
        .unwrap();
    }
    provider_symbols::upsert(
        &state.pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id,
            provider: PRICE_PROVIDER_PRECEDENCE[0],
            provider_symbol: "MSFT".to_owned(),
            asset_class: None,
            currency: Some("USD".to_owned()),
            enabled: true,
            created_at: fetched_at.clone(),
            updated_at: fetched_at,
        },
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        "GET",
        "/api/gains?start_date=2026-06-01&end_date=2026-06-30",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["percentage_method"], "money_weighted");
    assert_available(&body["totals"]["total_return_base"], "0.00");
    assert_available(&body["totals"]["total_return_percent"], "0.00");
    assert_unavailable_status(&body["totals"]["capital_gain_percent"]);
    assert_unavailable_status(&body["totals"]["currency_gain_percent"]);
}

async fn buy_msft(state: &AppState, instrument_id: i64, trade_date: &str, price: &str) {
    let (status, body) = send(
        state,
        "POST",
        "/api/transactions",
        json!({"instrument_id":instrument_id,"type":"Buy","trade_date":trade_date,
               "quantity":100,"price":price,"currency":"USD","fx_rate_to_base":"10"}),
    )
    .await;
    assert!(status.is_success(), "buy failed: {status} {body}");
}

async fn total_return_percent(state: &AppState, query: &str) -> serde_json::Value {
    let (status, body) = send(state, "GET", &format!("/api/gains?{query}"), json!({})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["totals"]["total_return_percent"].clone()
}

// A one-day period opens at the previous close: its clock starts there, so it is one day
// long rather than zero.
#[tokio::test]
async fn one_day_period_has_a_money_weighted_percent() {
    let state = AppState::for_tests().await;
    seed_june_fixture(&state).await;
    let percent = total_return_percent(&state, "start_date=2026-06-30&end_date=2026-06-30").await;
    assert_available(&percent, "20.00");
}

#[tokio::test]
async fn one_day_period_has_a_modified_dietz_percent() {
    let state = AppState::for_tests().await;
    seed_june_fixture(&state).await;
    let percent = total_return_percent(
        &state,
        "start_date=2026-06-30&end_date=2026-06-30&method=modified_dietz",
    )
    .await;
    assert_available(&percent, "20.00");
}

// Opening 10,000; a buy of 12,000 on the day sits at the period's end, so it is neutral:
// 24,000 at the end is the opening's 20% plus the buy.
#[tokio::test]
async fn a_buy_on_the_day_leaves_todays_percent_unchanged() {
    let state = AppState::for_tests().await;
    let instrument_id = seed_june_fixture(&state).await;
    buy_msft(&state, instrument_id, "2026-06-30", "12").await;
    let percent = total_return_percent(&state, "start_date=2026-06-30&end_date=2026-06-30").await;
    assert_available(&percent, "20.00");
}

// 1-30 June is 30 days from the opening close; a buy on 1 June is one day in, so its
// Modified Dietz weight is 29/30: 4,000 / (10,000 + 29/30 x 10,000) = 20.34%.
#[tokio::test]
async fn a_first_day_buy_counts_one_day_into_the_period() {
    let state = AppState::for_tests().await;
    let instrument_id = seed_june_fixture(&state).await;
    buy_msft(&state, instrument_id, "2026-06-01", "10").await;
    let percent = total_return_percent(
        &state,
        "start_date=2026-06-01&end_date=2026-06-30&method=modified_dietz",
    )
    .await;
    assert_available(&percent, "20.34");
}

// "All" holds nothing before its first trade, so it keeps counting from that trade: a
// 10,000 buy on 1 January worth 12,000 on 30 June is exactly 20%.
#[tokio::test]
async fn all_keeps_counting_from_the_first_trade() {
    let state = AppState::for_tests().await;
    seed_june_fixture(&state).await;
    let percent = total_return_percent(&state, "end_date=2026-06-30").await;
    assert_available(&percent, "20.00");
}

// A range from 30 June to 30 June a year later counts 366 days from the day before its
// first day, so Modified Dietz annualises it; one day shorter stays as-is.
#[tokio::test]
async fn modified_dietz_annualises_past_a_year_counted_from_the_opening() {
    let state = AppState::for_tests().await;
    seed_june_fixture(&state).await;
    for (start, kind) in [("2025-06-30", "annualised"), ("2025-07-01", "absolute")] {
        let (status, body) = send(
            &state,
            "GET",
            &format!("/api/gains?start_date={start}&end_date=2026-06-30&method=modified_dietz"),
            json!({}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["display_percent_kind"], kind, "start {start}");
    }
}
