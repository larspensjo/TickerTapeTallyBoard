use super::{assert_complete_value, assert_figure, assert_unavailable_reason, date, demo_at, get};
use crate::demo::coverage_dates;
use chrono::{Duration, NaiveDate};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Default)]
struct Coverage {
    certainties: BTreeSet<String>,
    reasons: BTreeSet<String>,
}

impl Coverage {
    fn record(&mut self, valuation: &Value) {
        for metric in ["pe", "ps"] {
            let figure = &valuation[metric];
            assert_figure(figure);
            self.certainties
                .insert(figure["certainty"].as_str().unwrap().to_owned());
            self.reasons.extend(
                figure["reasons"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| r["code"].as_str().unwrap().to_owned()),
            );
        }
    }

    fn assert_reached(&self, required_reasons: &[&str], today: NaiveDate, entry: &str) {
        assert_eq!(
            self.certainties,
            BTreeSet::from(["complete", "approximate", "unavailable"].map(str::to_owned)),
            "{today} {entry}"
        );
        for &reason in required_reasons {
            assert!(self.reasons.contains(reason), "{today} {entry}: {reason}");
        }
        for reason in ["quarter_close_too_old", "quarter_fx_too_old"] {
            assert!(!self.reasons.contains(reason), "{today} {entry}: {reason}");
        }
    }
}

fn decimal(value: &Value) -> Decimal {
    value.as_str().unwrap().parse().unwrap()
}

fn assert_recovery_valuation(valuation: &Value) {
    let close = decimal(&valuation["price"]["close"]);
    for (metric, expected) in [
        ("pe", close / dec!(4.32)),
        ("ps", close * dec!(100) / dec!(4800)),
    ] {
        assert_eq!(valuation[metric]["certainty"], "approximate");
        assert_eq!(decimal(&valuation[metric]["value"]), expected);
        assert_eq!(
            valuation[metric]["reasons"],
            json!([{ "code": "figures_disagree", "detail": "6.0%" }])
        );
    }
}

fn assert_foreign_report_valuation(valuation: &Value) {
    let price = &valuation["price"];
    let fx = &valuation["fx_conversion"];
    assert_eq!(price["currency"], "SEK");
    assert_eq!(fx["from"], "EUR");
    assert_eq!(fx["to"], "SEK");
    let rate = decimal(&fx["rate"]);
    assert!(rate > Decimal::ZERO);
    for field in ["date", "from_rate_date", "to_rate_date"] {
        assert_eq!(fx[field], price["date"]);
    }
    assert_complete_value(&valuation["pe"], decimal(&price["close"]) / dec!(4) / rate);
    assert_eq!(valuation["ps"]["certainty"], "complete");
}

#[tokio::test]
async fn offline_demo_reaches_quarter_valuation_states_on_bars_and_now_for_each_weekday() {
    for today in coverage_dates() {
        let state = demo_at(today).await;
        crate::db::testing::set_query_only(&state.pool).await;
        let holdings = get(&state, "/api/holdings").await;
        let mut bars = Coverage::default();
        let mut entries_now = Coverage::default();
        for row in holdings["holdings"].as_array().unwrap() {
            let id = row["instrument"]["id"].as_i64().unwrap();
            let symbol = row["instrument"]["symbol"].as_str().unwrap();
            let panel = get(&state, &format!("/api/instruments/{id}/fundamentals")).await;
            let quarters = panel["quarters"].as_array().unwrap();
            let now = &panel["latest_quarter_now"];
            for quarter in quarters {
                assert_figure(&quarter["sales"]);
                assert_figure(&quarter["eps"]);
                bars.record(&quarter["valuation"]);
            }
            if symbol == "GLBL" {
                assert!(quarters.is_empty(), "{today}: fund bars");
            }
            let Some(latest) = quarters.last() else {
                assert!(
                    matches!(symbol, "GLBL" | "VARV"),
                    "{today}: no bars for {symbol}"
                );
                assert_eq!(now, &Value::Null, "{today} {symbol}");
                continue;
            };
            entries_now.record(now);
            assert_eq!(now["period_end"], latest["period_end"]);
            assert_eq!(now["price"]["date"], json!(today));
            let bar = &latest["valuation"];
            match symbol {
                "NOVA" => {
                    let previous = &quarters[quarters.len() - 2]["valuation"];
                    let close = decimal(&previous["price"]["close"]);
                    assert_complete_value(&previous["pe"], close / dec!(4));
                    assert_complete_value(&previous["ps"], close * dec!(100) / dec!(4600));
                    assert_eq!(bar["price"]["date"], latest["period_end"]);
                    assert_eq!(decimal(&now["price"]["close"]), dec!(72));
                    assert_recovery_valuation(bar);
                    assert_recovery_valuation(now);
                }
                "NORD" => {
                    assert_eq!(bar["price"]["date"], latest["period_end"]);
                    assert_foreign_report_valuation(bar);
                    assert_foreign_report_valuation(now);
                }
                "ALBA" => {
                    for valuation in [bar, now] {
                        assert_unavailable_reason(&valuation["pe"], "loss_quarter", None);
                        let close = decimal(&valuation["price"]["close"]);
                        assert_complete_value(&valuation["ps"], close * dec!(100) / dec!(4800));
                    }
                }
                "SPRO" => {
                    let older = &quarters[..quarters.len() - 1];
                    assert!(!older.is_empty(), "{today}: no older SPRO bars");
                    for quarter in older {
                        for metric in ["pe", "ps"] {
                            assert_unavailable_reason(
                                &quarter["valuation"][metric],
                                "quarter_close_missing",
                                None,
                            );
                        }
                    }
                }
                "SKOG" => {
                    let split = today - Duration::days(200);
                    let detail = split.to_string();
                    let mut checked = 0;
                    for quarter in quarters {
                        let end = date(quarter["period_end"].as_str().unwrap());
                        // The missing report slot has its own quarter_missing reason.
                        if end < split && quarter["missing"] == false {
                            checked += 1;
                            for metric in ["pe", "ps"] {
                                assert_unavailable_reason(
                                    &quarter["valuation"][metric],
                                    "split_since_close",
                                    Some(&detail),
                                );
                            }
                        }
                    }
                    assert!(checked > 0, "{today}: no reported pre-split SKOG bars");
                }
                "HARV" => {
                    for valuation in quarters.iter().map(|q| &q["valuation"]).chain([now]) {
                        for metric in ["pe", "ps"] {
                            assert_unavailable_reason(
                                &valuation[metric],
                                "listing_unit_mismatch",
                                Some("0.2"),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        bars.assert_reached(
            &[
                "figures_disagree",
                "loss_quarter",
                "quarter_close_missing",
                "split_since_close",
                "listing_unit_mismatch",
            ],
            today,
            "historical bars",
        );
        entries_now.assert_reached(
            &["figures_disagree", "loss_quarter", "listing_unit_mismatch"],
            today,
            "now entries",
        );
        state.pool.close().await;
    }
}
