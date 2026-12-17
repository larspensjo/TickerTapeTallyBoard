//! Report boundaries with closes fetched on either side of a June 15 split.

use super::{assert_available, assert_unavailable, send, AppState};
use crate::api::test_support::split::{self, Holding, AFTER, BEFORE};
use crate::providers::MarketDataProvider::Yahoo;
use axum::http::StatusCode;
use serde_json::Value;

async fn gains(state: &AppState, start: u32, end: u32) -> Value {
    let uri =
        format!("/api/gains?start_date=2026-06-{start:02}&end_date=2026-06-{end:02}&method=simple");
    let (status, body) = send(state, "GET", &uri, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

#[tokio::test]
async fn post_period_split_with_a_close_fetched_before_it() {
    let state = split::state().await;
    let holding = Holding::buy(&state, "ZZPOST", "10", Yahoo).await;
    holding.close(&state, 12, 12, BEFORE).await;
    holding.split(&state).await;

    let body = gains(&state, 1, 12).await;
    assert_available(&body["totals"]["total_return_base"], "10.00");
    assert_available(&body["summary"]["market_value_base"], "60.00");
    assert_available(&body["rows"][0]["market_value_base"], "60.00");
}

#[tokio::test]
async fn in_period_split_with_a_stale_opening_close() {
    let (state, holding) = split::before_refresh().await;
    holding.close(&state, 16, 51, AFTER).await;

    // No trades in the range. Ten at 51 less five at 100 earns 10.
    let body = gains(&state, 13, 16).await;
    assert_available(&body["summary"]["market_value_base"], "510.00");
    assert_available(&body["totals"]["total_return_base"], "10.00");
    assert_available(&body["totals"]["total_return_percent"], "2.00");
}

#[tokio::test]
async fn split_on_the_first_reporting_day() {
    for (fetched_at, opening) in [(AFTER, 50), (BEFORE, 100)] {
        let state = split::state().await;
        let holding = Holding::buy(&state, "ZZFIRST", "80", Yahoo).await;
        holding.split(&state).await;
        holding.close(&state, 12, opening, fetched_at).await;
        holding.close(&state, 16, 51, AFTER).await;

        // Monday's split belongs to the period. Friday's close values
        // Sunday's five ledger shares at 500 SEK whichever copy was stored.
        let body = gains(&state, 15, 16).await;
        assert_available(&body["totals"]["total_return_base"], "10.00");
        assert_available(&body["summary"]["market_value_base"], "510.00");
    }
}

#[tokio::test]
async fn unknown_scale_excludes_the_row_with_a_reason() {
    let state = split::state().await;
    let unknown = Holding::buy(&state, "ZZUNKNOWN", "10", Yahoo).await;
    let known = Holding::buy(&state, "ZZKNOWN", "10", Yahoo).await;
    unknown.split(&state).await;
    let end = unknown.close(&state, 12, 12, BEFORE).await;
    known.close(&state, 12, 14, BEFORE).await;
    let update = sqlx::query("UPDATE prices SET fetched_at = 'unreadable' WHERE id = ?")
        .bind(end)
        .execute(&state.pool)
        .await
        .expect("corrupt only the split holding's end close");
    assert_eq!(update.rows_affected(), 1);

    let body = gains(&state, 1, 12).await;
    assert_eq!(body["totals"]["excluded_rows"], 1);
    assert_eq!(body["summary"]["excluded_rows"], 1);
    assert_available(&body["totals"]["total_return_base"], "20.00");
    assert_available(&body["summary"]["market_value_base"], "70.00");
    let rows = body["rows"].as_array().expect("gains rows");
    let row = |id: i64| rows.iter().find(|r| r["instrument"]["id"] == id).unwrap();
    assert_unavailable(
        &row(unknown.id)["market_value_base"],
        &["split_scale_unknown"],
    );
    assert_available(&row(known.id)["market_value_base"], "70.00");
}

#[tokio::test]
async fn unknown_opening_scale_excludes_the_row_from_period_totals() {
    let state = split::state().await;
    let unknown = Holding::buy(&state, "ZZOPENUNKNOWN", "10", Yahoo).await;
    let known = Holding::buy(&state, "ZZOPENKNOWN", "10", Yahoo).await;
    unknown.split(&state).await;
    let opening = unknown.close(&state, 12, 12, BEFORE).await;
    unknown.close(&state, 16, 6, AFTER).await;
    known.close(&state, 12, 12, BEFORE).await;
    known.close(&state, 16, 14, AFTER).await;
    let update = sqlx::query("UPDATE prices SET fetched_at = 'unreadable' WHERE id = ?")
        .bind(opening)
        .execute(&state.pool)
        .await
        .expect("corrupt only the split holding's opening close");
    assert_eq!(update.rows_affected(), 1);

    // The June 15 split follows the opening close, so its unreadable fetch
    // time leaves the opening scale unknown. The end close is post-split.
    let body = gains(&state, 13, 16).await;
    assert_eq!(body["totals"]["excluded_rows"], 1);
    assert_available(&body["totals"]["total_return_base"], "10.00");
    let rows = body["rows"].as_array().expect("gains rows");
    let row = |id: i64| rows.iter().find(|r| r["instrument"]["id"] == id).unwrap();
    assert_available(&row(unknown.id)["market_value_base"], "60.00");
    assert_available(&row(known.id)["market_value_base"], "70.00");
}
