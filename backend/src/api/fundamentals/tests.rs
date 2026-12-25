use super::*;
use crate::{
    api::{
        test_support::{seed_valued_at, send, SeededHoldingSpec},
        valued_holdings::load_valued_holdings,
    },
    clock::Clock,
    config::Mode,
    db::{
        fundamental_values::FetchWrite,
        fundamentals_sources::{GenerationWrite, LinkDefinition, LinkOrigin, PreviousLink},
        prices, provider_symbols,
    },
    domain::fundamentals::{FundamentalValue, FundamentalsSource},
    engine_logging::test_support::capture_errors,
    providers::MarketDataProvider,
};
use axum::http::StatusCode;
use chrono::Duration;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde_json::{json, Value};

mod demo_quarter_valuation;

const COMPANY_QUARTER_ENDS: [&str; 5] = [
    "2025-09-30",
    "2025-12-31",
    "2026-03-31",
    "2026-06-30",
    "2026-09-30",
];

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}
async fn demo() -> AppState {
    demo_at(date("2026-11-07")).await
}

async fn demo_at(today: NaiveDate) -> AppState {
    let state = AppState::for_tests()
        .await
        .with_clock(Clock::fixed(today))
        .with_mode(Mode::Demo);
    crate::demo::seed(&state.pool, today).await.unwrap();
    state
}
async fn get(state: &AppState, uri: &str) -> Value {
    let (status, body) = send(state, "GET", uri, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}
fn without_fundamentals(mut row: Value) -> Vec<u8> {
    row.as_object_mut().unwrap().remove("fundamentals");
    serde_json::to_vec(&row).unwrap()
}
fn assert_figure(f: &Value) {
    let certainty = f["certainty"].as_str().unwrap();
    assert!(f["reasons"].is_array());
    if matches!(certainty, "complete" | "approximate") {
        f["value"].as_str().unwrap().parse::<Decimal>().unwrap();
        if certainty == "approximate" {
            assert!(!f["reasons"].as_array().unwrap().is_empty());
        }
    } else {
        assert!(f["value"].is_null());
        assert!(!f["reasons"].as_array().unwrap().is_empty());
    }
}

#[tokio::test]
async fn offline_query_only_demo_endpoints_expose_every_figure_state_and_source_panel() {
    let state = demo().await;
    crate::db::testing::set_query_only(&state.pool).await;
    let holdings = get(&state, "/api/holdings").await;
    assert!(holdings["data_revision"].is_string());
    let mut certainties = std::collections::BTreeSet::new();
    let mut future = false;
    let mut passed = false;
    for row in holdings["holdings"].as_array().unwrap() {
        let id = row["instrument"]["id"].as_i64().unwrap();
        let symbol = row["instrument"]["symbol"].as_str().unwrap();
        let f = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
        assert_eq!(f["data_revision"], holdings["data_revision"]);
        for metric in ["pe", "ps", "profit_margin", "sales_growth"] {
            assert_figure(&f[metric]);
            certainties.insert(f[metric]["certainty"].as_str().unwrap().to_owned());
        }
        for quarter in f["quarters"].as_array().unwrap() {
            assert!(quarter.get("net_income").is_none());
            assert!(quarter.get("shares").is_none());
        }
        for field in [
            "symbol",
            "origin",
            "security_type",
            "classification",
            "status",
            "candidates",
            "last_success",
            "last_attempt_at",
            "last_attempt_outcome",
            "last_attempt_reason",
            "awaiting_figures",
        ] {
            assert!(f["source"].get(field).is_some(), "{symbol} {field}");
        }
        assert_eq!(
            row["fundamentals"],
            json!({"pe": f["pe"], "ps": f["ps"], "next_report": f["next_report"]}),
            "{symbol}"
        );
        if let Some(days) = f["next_report"]["days_until"].as_i64() {
            future |= days > 0;
            passed |= days < 0;
            assert_eq!(
                days,
                (date(f["next_report"]["date"].as_str().unwrap()) - state.clock.today()).num_days()
            );
        }
        match symbol {
            "NOVA" => {
                assert_complete_value(&f["pe"], dec!(72) / dec!(4.08));
                assert_complete_value(&f["ps"], dec!(7200) / dec!(4500));
                assert_eq!(f["last_report"]["certainty"], "confirmed");
                assert_eq!(f["next_report"]["certainty"], "confirmed");
                assert!(f["fx_conversion"].is_null());
            }
            "NORD" => {
                assert_eq!(f["next_report"]["certainty"], "confirmed");
                assert_eq!(f["next_report"]["reasons"][0]["code"], "report_date_passed");
                assert_eq!(f["pe"]["certainty"], "complete");
                assert_eq!(f["fx_conversion"]["from"], "EUR");
                assert_eq!(f["fx_conversion"]["to"], "SEK");
                assert!(f["fx_conversion"]["rate"].is_string());
            }
            "SKOG" => {
                assert_eq!(f["pe"]["certainty"], "approximate");
                assert_eq!(f["ps"]["certainty"], "approximate");
                assert!(f["quarters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|q| q["missing"] == true && q["sales"]["value"].is_null()));
                assert!(f["quarters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|q| q["eps"]["reasons"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|r| r["code"] == "eps_derived_from_net_income")));
                assert_eq!(f["next_report"]["reasons"][0]["code"], "estimate_passed");
            }
            "ALBA" => {
                assert!(f["pe"]["value"].is_null());
                assert_eq!(f["pe"]["reasons"][0]["code"], "loss_making");
                assert_eq!(f["ps"]["certainty"], "complete");
            }
            "GLBL" => {
                assert_eq!(f["pe"]["certainty"], "not_applicable");
                assert_eq!(f["next_report"]["certainty"], "not_applicable");
            }
            "VARV" => {
                assert_eq!(f["pe"]["reasons"][0]["code"], "no_fundamentals_source");
            }
            "HARV" => {
                assert_eq!(f["next_report"]["basis"], "nasdaq_expected");
                assert_eq!(f["share_basis"]["state"], "listing_unit_mismatch");
                assert_eq!(
                    f["share_basis"]["ratio"]
                        .as_str()
                        .unwrap()
                        .parse::<Decimal>()
                        .unwrap(),
                    dec!(0.2)
                );
                assert_eq!(f["profit_margin"]["certainty"], "complete");
            }
            "BRIM" => {
                // Only the substitute figures, verified without a market value.
                assert_eq!(f["share_basis"]["state"], "established");
                assert_eq!(f["pe"]["reasons"][0]["code"], "loss_making");
                assert_eq!(f["ps"]["certainty"], "approximate");
                assert_eq!(f["ps"]["reasons"][0]["code"], "share_count_undiluted");
            }
            _ => {}
        }
    }
    assert_eq!(
        certainties,
        ["complete", "approximate", "not_applicable", "unavailable"]
            .into_iter()
            .map(str::to_owned)
            .collect()
    );
    assert!(future && passed);
    let (status, _) = send(
        &state,
        "GET",
        "/api/instruments/999999/fundamentals",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = send(
        &state,
        "POST",
        "/api/prices/refresh",
        serde_json::json!({"mode":"latest"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn holdings_assembly_reuses_loaded_close_even_when_the_price_table_changes() {
    let state = demo().await;
    let baseline = get(&state, "/api/holdings").await;
    let loaded = load_valued_holdings(&state.pool, state.clock.today())
        .await
        .unwrap();
    let nova = loaded
        .iter()
        .find(|h| h.instrument.symbol == "NOVA")
        .unwrap();
    let old = nova.latest_price_snapshot().unwrap();
    // Inject a conflicting current close after valuation loading. Any second read
    // for either the ratio or same-date unit evidence makes the contract fail.
    prices::upsert(
        &state.pool,
        &prices::NewPrice {
            instrument_id: nova.instrument.id,
            provider: MarketDataProvider::Yahoo,
            provider_symbol: "NOVA".into(),
            date: old.date,
            close: old.close * dec!(2),
            currency: old.currency.clone(),
            fetched_at: format!("{}T13:00:00Z", state.clock.today()),
        },
    )
    .await
    .unwrap();
    let (rows, _) = crate::api::holdings::build_holdings(
        &state.pool,
        &state.clock,
        state.clock.today(),
        loaded,
        false,
    )
    .await
    .unwrap();
    for row in rows {
        let row = serde_json::to_value(row).unwrap();
        let original = baseline["holdings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["instrument"]["id"] == row["instrument"]["id"])
            .unwrap();
        assert_eq!(
            without_fundamentals(row.clone()),
            without_fundamentals(original.clone())
        );
        assert_eq!(row["fundamentals"], original["fundamentals"]);
    }
    let changed = get(&state, "/api/holdings").await;
    assert_ne!(
        changed["holdings"], baseline["holdings"],
        "injected table value is observable on the next valuation load"
    );
}

async fn seed_company(state: &AppState, id: i64) {
    seed_company_with_currencies(state, id, "SEK", "SEK").await;
}

async fn seed_company_with_currencies(state: &AppState, id: i64, report: &str, listing: &str) {
    seed_company_quarters(state, id, report, listing, &COMPANY_QUARTER_ENDS).await;
}

async fn seed_company_quarters(
    state: &AppState,
    id: i64,
    report: &str,
    listing: &str,
    ends: &[&str],
) {
    let today = state.clock.today();
    let mut values = Vec::new();
    for end in ends {
        for (metric, value) in [
            (Metric::Revenue, dec!(1000)),
            (Metric::DilutedEps, dec!(1)),
            (Metric::DilutedShares, dec!(100)),
            (Metric::DilutedNetIncome, dec!(100)),
        ] {
            values.push(FundamentalValue {
                period_type: PeriodType::Quarter,
                period_end: date(end),
                metric,
                value,
                currency: Some(report.into()),
            });
        }
    }
    values.push(FundamentalValue {
        period_type: PeriodType::Evidence,
        period_end: today,
        metric: Metric::MarketCap,
        value: dec!(10000),
        currency: Some(listing.into()),
    });
    let mut tx = state.pool.begin().await.unwrap();
    let write = FetchWrite {
        instrument_id: id,
        expected: None,
        verified: None,
        discovery: Some(LinkDefinition {
            source: Some(FundamentalsSource::Yahoo),
            symbol: Some("TEST".into()),
            security_type: Some("EQUITY".into()),
            classification: Classification::Equity,
            origin: LinkOrigin::Discovered,
            status: LinkStatus::Usable,
            candidates: "[]".into(),
        }),
        values,
        splits: vec![],
        at: format!("{today}T00:00:00Z"),
        seen_on: today,
        previous_success_on: None,
        status: AttemptStatus::Succeeded,
        reason: None,
        answered_request_set: Some(crate::providers::yahoo_fundamentals::REQUEST_SET),
    };
    assert!(matches!(
        fundamental_values::write_fetch(&mut tx, &write)
            .await
            .unwrap(),
        GenerationWrite::Applied(_)
    ));
    tx.commit().await.unwrap();
}

async fn company_with_headline_price() -> (AppState, i64) {
    let today = date("2026-11-07");
    let state = AppState::for_tests().await.with_clock(Clock::fixed(today));
    let id = seed_valued_at(
        &state,
        SeededHoldingSpec {
            symbol: "TEST",
            exchange: "STO",
            currency: "SEK",
            quantity: 10,
            price: "100",
            conviction: "High",
            price_date: today,
            fx_date: None,
            fx_rate: None,
        },
    )
    .await;
    (state, id)
}

async fn stored_sek_close(
    state: &AppState,
    id: i64,
    provider: MarketDataProvider,
    day: &str,
    close: Decimal,
    fetched_at: &str,
) -> prices::PriceRow {
    prices::upsert(
        &state.pool,
        &prices::NewPrice {
            instrument_id: id,
            provider,
            provider_symbol: "TEST".into(),
            date: date(day),
            close,
            currency: "SEK".into(),
            fetched_at: fetched_at.into(),
        },
    )
    .await
    .unwrap()
}

fn assert_complete_value(figure: &Value, value: Decimal) {
    assert_eq!(figure["certainty"], "complete");
    assert_eq!(
        figure["value"]
            .as_str()
            .unwrap()
            .parse::<Decimal>()
            .unwrap(),
        value
    );
    assert_eq!(figure["reasons"], json!([]));
}

fn assert_unavailable_reason(figure: &Value, code: &str, detail: Option<&str>) {
    assert_eq!(figure["certainty"], "unavailable");
    assert!(figure["value"].is_null());
    let reason = match detail {
        Some(detail) => json!({ "code": code, "detail": detail }),
        None => json!({ "code": code }),
    };
    assert_eq!(figure["reasons"], json!([reason]));
}

#[tokio::test]
async fn stock_page_values_each_quarter_at_its_close_and_now_at_the_headline_close() {
    let (state, id) = company_with_headline_price().await;
    seed_company(&state, id).await;
    // Make the last quarter's annualised figures differ from trailing-four figures.
    for (metric, value) in [
        (Metric::DilutedEps, "2"),
        (Metric::DilutedNetIncome, "200"),
        (Metric::Revenue, "2000"),
    ] {
        sqlx::query("UPDATE fundamental_values SET value = ? WHERE instrument_id = ? AND period_end = ? AND metric = ?")
            .bind(value)
            .bind(id)
            .bind("2026-09-30")
            .bind(metric.as_str())
            .execute(&state.pool)
            .await
            .unwrap();
    }
    let url = format!("/api/instruments/{id}/fundamentals");
    let before = get(&state, &url).await;
    let results = [
        (dec!(80), dec!(20), dec!(2)),
        (dec!(84), dec!(21), dec!(2.1)),
        (dec!(88), dec!(22), dec!(2.2)),
        (dec!(92), dec!(23), dec!(2.3)),
        (dec!(96), dec!(12), dec!(1.2)),
    ];
    for (end, (close, _, _)) in COMPANY_QUARTER_ENDS.into_iter().zip(results) {
        stored_sek_close(
            &state,
            id,
            MarketDataProvider::Yahoo,
            end,
            close,
            "2026-11-07T08:00:00Z",
        )
        .await;
    }

    let panel = get(&state, &url).await;
    let quarters = panel["quarters"].as_array().unwrap();
    assert_eq!(quarters.len(), COMPANY_QUARTER_ENDS.len());
    for ((quarter, end), (close, pe, ps)) in quarters.iter().zip(COMPANY_QUARTER_ENDS).zip(results)
    {
        assert_eq!(quarter["period_end"], end);
        let valuation = &quarter["valuation"];
        assert_eq!(
            valuation["price"],
            json!({ "date": end, "close": close.to_string(), "currency": "SEK" })
        );
        assert!(valuation["fx_conversion"].is_null());
        // EPS × 4 = 4 (latest 8). Sales × 4 / diluted shares = 40 (latest 80).
        assert_complete_value(&valuation["pe"], pe);
        assert_complete_value(&valuation["ps"], ps);
    }
    let now = &panel["latest_quarter_now"];
    assert_eq!(now["period_end"], "2026-09-30");
    assert_eq!(
        now["price"],
        json!({ "date": "2026-11-07", "close": "100", "currency": "SEK" })
    );
    assert!(now["fx_conversion"].is_null());
    assert_complete_value(&now["pe"], dec!(12.5)); // 100 / 8
    assert_complete_value(&now["ps"], dec!(1.25)); // 100 / 80
    for metric in ["pe", "ps", "next_report"] {
        assert_eq!(panel[metric], before[metric]);
    }
    assert_complete_value(&panel["pe"], dec!(20)); // 100 / (1 + 1 + 1 + 2)
    assert_complete_value(&panel["ps"], dec!(2)); // 100 × 100 / 5,000
    let holdings = get(&state, "/api/holdings").await;
    let fundamentals = &holdings["holdings"][0]["fundamentals"];
    assert_eq!(
        fundamentals,
        &json!({ "pe": panel["pe"], "ps": panel["ps"], "next_report": panel["next_report"] })
    );
}

#[tokio::test]
async fn historical_valuation_converts_at_the_located_close_date() {
    let (state, id) = company_with_headline_price().await;
    seed_company_with_currencies(&state, id, "EUR", "SEK").await;
    stored_sek_close(
        &state,
        id,
        MarketDataProvider::Yahoo,
        "2026-09-29",
        dec!(96),
        "2026-11-07T08:00:00Z",
    )
    .await;
    for (day, rate) in [
        ("2026-09-28", dec!(8)),
        ("2026-09-30", dec!(16)),
        ("2026-11-07", dec!(10)),
    ] {
        fx_rates::upsert(
            &state.pool,
            &fx_rates::NewFxRate {
                base: "EUR".into(),
                quote: "SEK".into(),
                date: date(day),
                rate,
                provider: BASE_FX_PROVIDER,
                fetched_at: "2026-11-07T08:00:00Z".into(),
            },
        )
        .await
        .unwrap();
    }

    let panel = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    let quarter = &panel["quarters"][4];
    assert_eq!(quarter["period_end"], "2026-09-30");
    let valuation = &quarter["valuation"];
    assert_eq!(valuation["price"]["date"], "2026-09-29");
    assert_eq!(
        valuation["fx_conversion"],
        json!({
            "from": "EUR", "to": "SEK", "rate": "8", "date": "2026-09-29",
            "from_rate_date": "2026-09-28", "to_rate_date": "2026-09-29"
        })
    );
    assert_complete_value(&valuation["pe"], dec!(3)); // 96 / (4 × 8)
    assert_complete_value(&valuation["ps"], dec!(0.3)); // 96 / (40 × 8)
    assert_complete_value(&panel["pe"], dec!(2.5)); // 100 / (4 × 10)
    assert_complete_value(&panel["ps"], dec!(0.25)); // 100 / (40 × 10)
    assert_eq!(
        panel["latest_quarter_now"]["fx_conversion"],
        panel["fx_conversion"]
    );
}

#[tokio::test]
async fn old_and_split_stale_closes_keep_the_price_and_explain_the_rejection() {
    let (state, id) = company_with_headline_price().await;
    seed_company(&state, id).await;
    provider_symbols::upsert(
        &state.pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id: id,
            provider: MarketDataProvider::NasdaqNordic,
            provider_symbol: "TEST".into(),
            asset_class: None,
            currency: Some("SEK".into()),
            enabled: true,
            created_at: "2026-11-07T08:00:00Z".into(),
            updated_at: "2026-11-07T08:00:00Z".into(),
        },
    )
    .await
    .unwrap();
    for (provider, day, fetched_at) in [
        (
            MarketDataProvider::Yahoo,
            "2025-09-22",
            "2026-11-07T08:00:00Z",
        ),
        (
            MarketDataProvider::NasdaqNordic,
            "2026-03-31",
            "2026-11-07T08:00:00Z",
        ),
        (
            MarketDataProvider::Yahoo,
            "2026-06-30",
            "2026-07-15T00:30:00+02:00",
        ),
    ] {
        stored_sek_close(&state, id, provider, day, dec!(80), fetched_at).await;
    }
    let (status, body) = send(
        &state,
        "POST",
        "/api/transactions",
        json!({
            "instrument_id": id, "type": "Split", "trade_date": "2026-07-15", "quantity": 10
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let panel = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    for (index, end, close, code, detail) in [
        // Six weekdays after the close through September 30.
        (
            0,
            "2025-09-30",
            "2025-09-22",
            "quarter_close_too_old",
            "2025-09-22",
        ),
        // Nasdaq Nordic has no Yahoo close on this date and does not restate.
        (
            2,
            "2026-03-31",
            "2026-03-31",
            "split_since_close",
            "2026-07-15",
        ),
        // July 15 at 00:30 +02:00 is July 14 UTC, before the ledger split.
        (
            3,
            "2026-06-30",
            "2026-06-30",
            "split_since_close",
            "2026-07-15",
        ),
    ] {
        let quarter = &panel["quarters"][index];
        assert_eq!(quarter["period_end"], end);
        let valuation = &quarter["valuation"];
        assert_eq!(
            valuation["price"],
            json!({ "date": close, "close": "80", "currency": "SEK" })
        );
        for metric in ["pe", "ps"] {
            assert_unavailable_reason(&valuation[metric], code, Some(detail));
        }
    }
}

#[tokio::test]
async fn stock_page_returns_only_the_latest_eight_slots_with_valuations() {
    let (state, id) = company_with_headline_price().await;
    let ends = [
        "2024-06-30",
        "2024-09-30",
        "2024-12-31",
        "2025-03-31",
        "2025-06-30",
        "2025-09-30",
        "2025-12-31",
        "2026-03-31",
        "2026-06-30",
        "2026-09-30",
    ];
    seed_company_quarters(&state, id, "SEK", "SEK", &ends).await;
    // The two older closes would fail the request if the loader read past the card window.
    for (index, end) in ends.into_iter().enumerate() {
        let fetched_at = if index < 2 {
            "invalid"
        } else {
            "2026-11-07T08:00:00Z"
        };
        stored_sek_close(
            &state,
            id,
            MarketDataProvider::Yahoo,
            end,
            dec!(80),
            fetched_at,
        )
        .await;
    }
    let panel = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    let quarters = panel["quarters"].as_array().unwrap();
    assert_eq!(quarters.len(), 8);
    for (quarter, end) in quarters.iter().zip(&ends[2..]) {
        assert_eq!(quarter["period_end"], *end);
        assert_complete_value(&quarter["valuation"]["pe"], dec!(20)); // 80 / 4
        assert_complete_value(&quarter["valuation"]["ps"], dec!(2)); // 80 / 40
    }
    assert_complete_value(&panel["sales_growth"], Decimal::ZERO);
}

#[tokio::test]
async fn stock_page_values_every_slot_even_without_any_quarter_end_closes() {
    let (state, id) = company_with_headline_price().await;
    seed_company(&state, id).await;
    let panel = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    let quarters = panel["quarters"].as_array().unwrap();
    assert_eq!(quarters.len(), COMPANY_QUARTER_ENDS.len());
    for (quarter, end) in quarters.iter().zip(COMPANY_QUARTER_ENDS) {
        assert_eq!(quarter["period_end"], end);
        let valuation = &quarter["valuation"];
        assert_eq!(valuation.get("price"), Some(&Value::Null));
        for metric in ["pe", "ps"] {
            assert_unavailable_reason(&valuation[metric], "quarter_close_missing", None);
        }
    }
    assert_complete_value(&panel["latest_quarter_now"]["pe"], dec!(25));
    assert_complete_value(&panel["latest_quarter_now"]["ps"], dec!(2.5));
}

#[tokio::test]
async fn holdings_skip_a_corrupt_close_used_only_by_the_stock_card() {
    let (state, id) = company_with_headline_price().await;
    seed_company(&state, id).await;
    // Keep the daily-change lookup on November 6, after the historical close.
    stored_sek_close(
        &state,
        id,
        MarketDataProvider::Yahoo,
        "2026-11-06",
        dec!(98),
        "2026-11-07T08:00:00Z",
    )
    .await;
    let fetched_at = "2026-11-07T08:00:00Z";
    let close = stored_sek_close(
        &state,
        id,
        MarketDataProvider::Yahoo,
        "2026-09-30",
        dec!(80),
        fetched_at,
    )
    .await;
    let baseline = get(&state, "/api/holdings").await;
    let uri = format!("/api/instruments/{id}/fundamentals");
    for (field, stored_close, stored_fetched_at) in [
        ("close", "invalid", fetched_at),
        ("fetched_at", "80", "invalid"),
    ] {
        sqlx::query("UPDATE prices SET close = ?, fetched_at = ? WHERE id = ?")
            .bind(stored_close)
            .bind(stored_fetched_at)
            .bind(close.id)
            .execute(&state.pool)
            .await
            .unwrap();
        let after = get(&state, "/api/holdings").await;
        assert_eq!(after["holdings"], baseline["holdings"]);
        assert_complete_value(&after["holdings"][0]["fundamentals"]["pe"], dec!(25));
        assert_complete_value(&after["holdings"][0]["fundamentals"]["ps"], dec!(2.5));

        let ((status, body), errors) = capture_errors(send(&state, "GET", &uri, Value::Null)).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
        assert_eq!(errors.len(), 1, "{errors:?}");
        let context = format!(
            "quarter-end close lookup failed instrument_id={id} period_end=2026-09-30: decode error: row_id={} field={field} ",
            close.id
        );
        assert!(errors[0].contains(&context), "{errors:?}");
    }
}

#[tokio::test]
async fn fundamentals_are_additive_and_corrections_exclude_all_set_aside_history() {
    let today = date("2026-11-07");
    let state = AppState::for_tests().await.with_clock(Clock::fixed(today));
    let id = seed_valued_at(
        &state,
        SeededHoldingSpec {
            symbol: "TEST",
            exchange: "STO",
            currency: "SEK",
            quantity: 10,
            price: "100",
            conviction: "High",
            price_date: today,
            fx_date: None,
            fx_rate: None,
        },
    )
    .await;
    let before = get(&state, "/api/holdings").await;
    seed_company(&state, id).await;
    let after = get(&state, "/api/holdings").await;
    assert_eq!(
        without_fundamentals(before["holdings"][0].clone()),
        without_fundamentals(after["holdings"][0].clone())
    );
    assert_eq!(after["holdings"][0]["fundamentals"]["pe"]["value"], "25");
    let old = fundamentals_sources::find(&state.pool, id)
        .await
        .unwrap()
        .unwrap();
    fundamentals_sources::correct(
        &state.pool,
        id,
        Some(old.definition.clone()),
        Some(PreviousLink::SameCompany),
        &format!("{today}T01:00:00Z"),
    )
    .await
    .unwrap();
    let retained = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    assert_eq!(retained["pe"]["value"], "25");
    assert_eq!(retained["source"]["awaiting_figures"], false);
    fundamentals_sources::correct(
        &state.pool,
        id,
        None,
        Some(PreviousLink::SameCompany),
        &format!("{today}T01:30:00Z"),
    )
    .await
    .unwrap();
    let pending = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    assert_eq!(pending["pe"]["value"], "25");
    assert_eq!(pending["source"]["status"], "PENDING");
    fundamentals_sources::correct(
        &state.pool,
        id,
        Some(old.definition),
        Some(PreviousLink::WrongCompany),
        &format!("{today}T02:00:00Z"),
    )
    .await
    .unwrap();
    let response = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    assert_eq!(response["source"]["awaiting_figures"], true);
    assert!(response["quarters"].as_array().unwrap().is_empty());
    assert_eq!(response.get("latest_quarter_now"), Some(&Value::Null));
    assert_eq!(response["pe"]["reasons"][0]["code"], "awaiting_figures");
    assert_eq!(
        response["next_report"]["reasons"][0]["code"],
        "awaiting_figures"
    );
    assert!(response["last_report"]["period_end"].is_null());
    let holdings = get(&state, "/api/holdings").await;
    assert_eq!(
        holdings["holdings"][0]["fundamentals"]["pe"]["reasons"][0]["code"],
        "awaiting_figures"
    );
    finish_attempt(&state, id, AttemptStatus::Empty).await;
    let empty = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    assert_eq!(empty["source"]["awaiting_figures"], false);
    assert_eq!(empty["source"]["last_attempt_outcome"], "EMPTY");
    assert_eq!(empty["pe"]["reasons"][0]["code"], "too_few_quarters");
    assert_eq!(
        empty["next_report"]["reasons"][0]["code"],
        "too_few_quarters"
    );
    assert!(empty["quarters"].as_array().unwrap().is_empty());
    let holdings = get(&state, "/api/holdings").await;
    assert_eq!(holdings["holdings"][0]["fundamentals"]["pe"], empty["pe"]);
}

async fn finish_attempt(state: &AppState, id: i64, status: AttemptStatus) {
    let link = fundamentals_sources::find(&state.pool, id)
        .await
        .unwrap()
        .unwrap();
    let mut tx = state.pool.begin().await.unwrap();
    assert!(matches!(
        fundamental_values::write_fetch(
            &mut tx,
            &FetchWrite {
                instrument_id: id,
                expected: Some(link.token),
                discovery: None,
                verified: None,
                values: vec![],
                splits: vec![],
                at: format!("{}T14:00:00Z", state.clock.today()),
                seen_on: state.clock.today(),
                previous_success_on: None,
                status,
                reason: (status == AttemptStatus::Failed)
                    .then(|| "temporary source failure".into()),
                answered_request_set: Some(crate::providers::yahoo_fundamentals::REQUEST_SET),
            }
        )
        .await
        .unwrap(),
        GenerationWrite::Applied(_)
    ));
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn failed_attempts_stay_in_the_panel_until_last_good_figures_are_stale() {
    let state = demo().await;
    let nova = instruments::list(&state.pool)
        .await
        .unwrap()
        .into_iter()
        .find(|i| i.symbol == "NOVA")
        .unwrap();
    let uri = format!("/api/instruments/{}/fundamentals", nova.id);
    finish_attempt(&state, nova.id, AttemptStatus::Failed).await;
    let recent = get(&state, &uri).await;
    assert_eq!(recent["pe"]["certainty"], "complete");
    assert_eq!(recent["source"]["last_attempt_outcome"], "FAILED");
    assert_eq!(
        recent["source"]["last_attempt_reason"],
        "temporary source failure"
    );
    assert_eq!(recent["source"]["last_success"], "2026-11-07T12:00:00Z");
    let later = state
        .clone()
        .with_clock(Clock::fixed(state.clock.today() + Duration::days(7)));
    let seventh = get(&later, &uri).await;
    assert!(!seventh["pe"]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["code"] == "source_unreachable"));
    let later = state
        .clone()
        .with_clock(Clock::fixed(state.clock.today() + Duration::days(8)));
    let stale = get(&later, &uri).await;
    assert_eq!(stale["pe"]["certainty"], "approximate");
    let outage = stale["pe"]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["code"] == "source_unreachable")
        .unwrap();
    assert_eq!(outage["detail"], "2026-11-07");
    let holdings = get(&later, "/api/holdings").await;
    let row = holdings["holdings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["instrument"]["id"] == nova.id)
        .unwrap();
    assert_eq!(row["fundamentals"]["pe"], stale["pe"]);
}

#[tokio::test]
async fn holdings_do_not_decode_panel_candidates_or_irrelevant_observations() {
    let state = demo().await;
    let nova = instruments::list(&state.pool)
        .await
        .unwrap()
        .into_iter()
        .find(|i| i.symbol == "NOVA")
        .unwrap();
    let before = get(&state, "/api/holdings").await;
    crate::db::testing::corrupt_fundamentals_panel_data(&state.pool, nova.id).await;
    let after = get(&state, "/api/holdings").await;
    let row = |body: &Value| {
        body["holdings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["instrument"]["id"] == nova.id)
            .unwrap()["fundamentals"]
            .clone()
    };
    assert_eq!(row(&after), row(&before));
    let (status, _) = send(
        &state,
        "GET",
        &format!("/api/instruments/{}/fundamentals", nova.id),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn holdings_assembly_reuses_the_loaded_ledger_without_decoding_it_again() {
    let state = demo().await;
    let baseline = get(&state, "/api/holdings").await;
    let loaded = load_valued_holdings(&state.pool, state.clock.today())
        .await
        .unwrap();
    let id = loaded
        .iter()
        .find(|h| h.instrument.symbol == "NOVA")
        .unwrap()
        .instrument
        .id;
    crate::db::testing::corrupt_ledger_price(&state.pool, id).await;
    let (rows, _) = crate::api::holdings::build_holdings(
        &state.pool,
        &state.clock,
        state.clock.today(),
        loaded,
        false,
    )
    .await
    .unwrap();
    let row = rows
        .into_iter()
        .map(|r| serde_json::to_value(r).unwrap())
        .find(|r| r["instrument"]["id"] == id)
        .unwrap();
    let original = baseline["holdings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["instrument"]["id"] == id)
        .unwrap();
    assert_eq!(row, *original);
}

#[tokio::test]
async fn holdings_ratios_reuse_loaded_listing_fx_after_the_rate_table_changes() {
    let today = date("2026-11-07");
    let state = AppState::for_tests().await.with_clock(Clock::fixed(today));
    let id = seed_valued_at(
        &state,
        SeededHoldingSpec {
            symbol: "CROSS",
            exchange: "NYSE",
            currency: "USD",
            quantity: 10,
            price: "100",
            conviction: "High",
            price_date: today,
            fx_date: Some(today),
            fx_rate: Some("10"),
        },
    )
    .await;
    seed_company_with_currencies(&state, id, "EUR", "USD").await;
    let mut rate = fx_rates::NewFxRate {
        base: "EUR".into(),
        quote: "SEK".into(),
        date: today,
        rate: dec!(11),
        provider: BASE_FX_PROVIDER,
        fetched_at: format!("{today}T12:00:00Z"),
    };
    fx_rates::upsert(&state.pool, &rate).await.unwrap();
    let before = get(&state, "/api/holdings").await;
    let panel = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
    assert_eq!(
        panel["fx_conversion"]["rate"]
            .as_str()
            .unwrap()
            .parse::<Decimal>()
            .unwrap(),
        dec!(1.1)
    );
    let loaded = load_valued_holdings(&state.pool, today).await.unwrap();
    rate.base = "USD".into();
    rate.rate = dec!(20);
    fx_rates::upsert(&state.pool, &rate).await.unwrap();
    let (rows, _) =
        crate::api::holdings::build_holdings(&state.pool, &state.clock, today, loaded, false)
            .await
            .unwrap();
    let row = serde_json::to_value(&rows[0]).unwrap();
    assert_eq!(row, before["holdings"][0]);
    let after = get(&state, "/api/holdings").await;
    assert_ne!(
        after["holdings"][0]["fundamentals"]["pe"],
        row["fundamentals"]["pe"]
    );
}

#[tokio::test]
async fn report_days_follow_the_backend_clock_and_passed_dates_keep_their_source() {
    let state = demo().await;
    let instruments = instruments::list(&state.pool).await.unwrap();
    for (symbol, reason) in [
        ("NOVA", "report_date_passed"),
        ("HARV", "estimate_passed"),
        ("ALBA", "estimate_passed"),
    ] {
        let instrument = instruments.iter().find(|i| i.symbol == symbol).unwrap();
        let uri = format!("/api/instruments/{}/fundamentals", instrument.id);
        let first = get(&state, &uri).await;
        let due = date(first["next_report"]["date"].as_str().unwrap());
        let later = state
            .clone()
            .with_clock(Clock::fixed(due + Duration::days(2)));
        let second = get(&later, &uri).await;
        assert_eq!(second["next_report"]["date"], first["next_report"]["date"]);
        assert_eq!(
            second["next_report"]["basis"],
            first["next_report"]["basis"]
        );
        assert_eq!(second["next_report"]["days_until"], -2);
        assert_eq!(second["next_report"]["reasons"][0]["code"], reason);
    }
}

#[tokio::test]
async fn current_ticker_and_wrong_company_corrections_exclude_old_next_and_last_dates() {
    use crate::db::{provider_symbols, report_announcements as repo};
    for wrong_company in [false, true] {
        let state = demo().await;
        let nova = instruments::list(&state.pool)
            .await
            .unwrap()
            .into_iter()
            .find(|i| i.symbol == "NOVA")
            .unwrap();
        let id = nova.id;
        let uri = format!("/api/instruments/{id}/fundamentals");
        let before = get(&state, &uri).await;
        assert_eq!(before["next_report"]["certainty"], "confirmed");
        assert_eq!(before["last_report"]["certainty"], "confirmed");
        if wrong_company {
            let link = fundamentals_sources::find(&state.pool, id)
                .await
                .unwrap()
                .unwrap();
            let corrected = fundamentals_sources::correct(
                &state.pool,
                id,
                Some(link.definition),
                Some(PreviousLink::WrongCompany),
                "2026-11-07T14:00:00Z",
            )
            .await
            .unwrap();
            // Even if the replacement uses the same symbol and has already fetched
            // the same quarter, set-aside announcement history cannot confirm it.
            let mut tx = state.pool.begin().await.unwrap();
            let mut write = FetchWrite {
                instrument_id: id,
                expected: Some(corrected.token),
                discovery: None,
                verified: None,
                values: vec![],
                splits: vec![],
                at: "2026-11-07T15:00:00Z".into(),
                seen_on: state.clock.today(),
                previous_success_on: None,
                status: AttemptStatus::Succeeded,
                reason: None,
                answered_request_set: Some(crate::providers::yahoo_fundamentals::REQUEST_SET),
            };
            write.values.push(FundamentalValue {
                period_type: PeriodType::Quarter,
                period_end: date(before["last_report"]["period_end"].as_str().unwrap()),
                metric: Metric::Revenue,
                value: dec!(100),
                currency: Some("USD".into()),
            });
            fundamental_values::write_fetch(&mut tx, &write)
                .await
                .unwrap();
            tx.commit().await.unwrap();
        } else {
            provider_symbols::upsert(
                &state.pool,
                &provider_symbols::NewProviderSymbol {
                    instrument_id: id,
                    provider: MarketDataProvider::Yahoo,
                    provider_symbol: "RIGHT".into(),
                    asset_class: None,
                    currency: Some("USD".into()),
                    enabled: true,
                    created_at: "2026-11-07T14:00:00Z".into(),
                    updated_at: "2026-11-07T14:00:00Z".into(),
                },
            )
            .await
            .unwrap();
        }
        let after = get(&state, &uri).await;
        assert_ne!(after["next_report"]["certainty"], "confirmed");
        assert_ne!(after["last_report"]["certainty"], "confirmed");
        assert!(repo::current(&state.pool, id).await.unwrap().is_empty());
        assert_eq!(repo::list(&state.pool, id).await.unwrap().len(), 2);
        let holdings = get(&state, "/api/holdings").await;
        let row = holdings["holdings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["instrument"]["id"] == id)
            .unwrap();
        assert_eq!(row["fundamentals"]["next_report"], after["next_report"]);
    }
}

/// Store a recorded public answer as this instrument's figures.
async fn seed_recorded_answer(state: &AppState, id: i64, file: &str) {
    let body = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/fundamentals")
            .join(file),
    )
    .unwrap();
    let values =
        crate::providers::yahoo_fundamentals::YahooFundamentalsClient::parse_response(&body)
            .unwrap();
    seed_company(state, id).await;
    sqlx::query("DELETE FROM fundamental_values")
        .execute(&state.pool)
        .await
        .unwrap();
    let link = fundamentals_sources::find(&state.pool, id)
        .await
        .unwrap()
        .unwrap();
    let today = state.clock.today();
    let mut tx = state.pool.begin().await.unwrap();
    fundamental_values::write_fetch(
        &mut tx,
        &FetchWrite {
            instrument_id: id,
            expected: Some(link.token),
            verified: None,
            discovery: None,
            values,
            splits: vec![],
            at: format!("{today}T00:00:00Z"),
            seen_on: today,
            previous_success_on: None,
            status: AttemptStatus::Succeeded,
            reason: None,
            answered_request_set: Some(crate::providers::yahoo_fundamentals::REQUEST_SET),
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[tokio::test]
async fn substitute_ratios_agree_on_every_page_and_no_provider_ratio_is_sent() {
    let today = date("2026-12-25");
    let state = AppState::for_tests().await.with_clock(Clock::fixed(today));
    let id = seed_valued_at(
        &state,
        SeededHoldingSpec {
            symbol: "TEST",
            exchange: "NYSE",
            currency: "USD",
            quantity: 10,
            price: "205.03",
            conviction: "High",
            price_date: today,
            fx_date: Some(today),
            fx_rate: Some("10"),
        },
    )
    .await;
    seed_recorded_answer(&state, id, "yahoo_timeseries_withdrawn_sap.json").await;
    prices::upsert(
        &state.pool,
        &prices::NewPrice {
            instrument_id: id,
            provider: MarketDataProvider::Yahoo,
            provider_symbol: "TEST".into(),
            date: date("2026-09-30"),
            close: dec!(208.48),
            currency: "USD".into(),
            fetched_at: "2026-10-01T12:00:00Z".into(),
        },
    )
    .await
    .unwrap();
    let store_rate = |base: &'static str, day: &'static str, rate: Decimal| {
        let pool = state.pool.clone();
        async move {
            fx_rates::upsert(
                &pool,
                &fx_rates::NewFxRate {
                    base: base.into(),
                    quote: "SEK".into(),
                    date: date(day),
                    rate,
                    provider: BASE_FX_PROVIDER,
                    fetched_at: "2026-12-25T12:00:00Z".into(),
                },
            )
            .await
            .unwrap();
        }
    };
    store_rate("EUR", "2026-12-25", dec!(10) / dec!(0.88283)).await;
    store_rate("USD", "2026-09-30", dec!(10)).await;
    let page = format!("/api/instruments/{id}/fundamentals");
    // Without the quarter-end rate every page stays blank and says why.
    let panel = get(&state, &page).await;
    assert_unavailable_reason(&panel["pe"], "unit_rate_missing", None);
    let holdings = get(&state, "/api/holdings").await;
    assert_unavailable_reason(
        &holdings["holdings"][0]["fundamentals"]["ps"],
        "unit_rate_missing",
        None,
    );

    store_rate("EUR", "2026-09-30", dec!(10) / dec!(0.88283)).await;
    let panel = get(&state, &page).await;
    let holdings = get(&state, "/api/holdings").await;
    assert_eq!(panel["pe"]["certainty"], "approximate");
    assert!(panel["pe"]["value"].as_str().unwrap().starts_with("26.1"));
    assert!(panel["ps"]["value"].as_str().unwrap().starts_with("5.30"));
    assert_eq!(panel["pe"]["reasons"][0]["code"], "share_count_undiluted");
    for ratio in ["pe", "ps"] {
        assert_eq!(holdings["holdings"][0]["fundamentals"][ratio], panel[ratio]);
    }
    let quarter = &panel["quarters"][4];
    assert_eq!(quarter["sales"]["certainty"], "approximate");
    assert_eq!(quarter["eps"]["certainty"], "approximate");

    let opportunities = get(&state, "/api/opportunities").await;
    for body in [&panel, &holdings, &opportunities] {
        let text = body.to_string();
        for provider_ratio in ["4.709901", "3.501063", "PRICE_TO_BOOK", "COMMON_EQUITY"] {
            assert!(!text.contains(provider_ratio), "{provider_ratio}");
        }
    }
}
