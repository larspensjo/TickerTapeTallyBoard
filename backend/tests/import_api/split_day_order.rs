use serde_json::json;

use super::{
    avanza_csv, send_bytes, send_json, send_json_body, test_state, AppState, StatusCode, Value,
    STOCK_BUY,
};

const AVANZA_PREVIEW: &str = "/api/import/avanza/preview";
const APPEND_PREVIEW: &str = "/api/import/avanza/preview?mode=append";
const AVANZA_COMMIT: &str = "/api/import/avanza/commit";
const SPLIT_DATE: &str = "2026-01-02";
const SPLIT_REFUSAL: &str = "split_after_same_day_row";
const SELL_EXCEEDS_POSITION: &str = "sell_exceeds_position";
const SELL_EIGHT: &str = "2026-01-02;ISK;Sälj;Synthetic Stock;8;10;800;SEK;0;10;USD;US0000000001;";
const SELL_THREE: &str = "2026-01-02;ISK;Sälj;Synthetic Stock;3;10;300;SEK;0;10;USD;US0000000001;";
const BUY_TEN: &str = "2026-01-01;ISK;Köp;Synthetic Stock;10;10;-1000;SEK;0;10;USD;US0000000001;";
const SPLIT_REMOVE_FIVE: &str =
    "2026-01-02;ISK;Split värdepapper;Synthetic Stock;-5;;;;;;USD;US0000000001;";
const SPLIT_ADD_TEN: &str =
    "2026-01-02;ISK;Split värdepapper;Synthetic Stock;10;;;;;;USD;US0000000001;";
const SPLIT_DELTA_FIVE: &str =
    "2026-01-02;ISK;Split värdepapper;Synthetic Stock;5;;;;;;USD;US0000000001;";
const LISTED_TRADE_RECOVERY: &[&str] =
    &["export lists", "already imported", "note", "edits", "delet"];

async fn preview(state: &AppState, uri: &str, csv: &str) -> Value {
    let (status, body) = send_bytes(state, uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "preview: {body}");
    body
}

async fn first_import(state: &AppState, csv: &str) -> i64 {
    let (status, body) = send_bytes(state, AVANZA_COMMIT, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "first import: {body}");
    body["batch_id"].as_i64().expect("batch id")
}

async fn get(state: &AppState, uri: &str) -> Value {
    let (status, body) = send_json(state, "GET", uri).await;
    assert_eq!(status, StatusCode::OK, "GET {uri}: {body}");
    body
}

async fn assert_position_is_two(state: &AppState) {
    let body = get(state, "/api/holdings").await;
    let holdings = body["holdings"].as_array().expect("holdings array");
    assert_eq!(holdings.len(), 1, "holdings: {body}");
    assert_eq!(holdings[0]["quantity"], 2, "holdings: {body}");
}

fn preview_error<'a>(preview: &'a Value, code: &str) -> &'a Value {
    preview["errors"]
        .as_array()
        .expect("preview errors array")
        .iter()
        .find(|error| error["code"] == code)
        .unwrap_or_else(|| panic!("expected {code} in preview: {preview}"))
}

fn assert_commit_refused(status: StatusCode, body: &Value, code: &str, preview: &Value) {
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "preview errors: {}; commit: {body}",
        preview["errors"]
    );
    assert_eq!(body["error"]["code"], code, "commit: {body}");
}

fn assert_split_refusal_message(error: &Value, recovery_phrases: &[&str]) {
    let message = error["message"]
        .as_str()
        .expect("split refusal message")
        .to_lowercase();
    for phrase in ["synthetic stock", SPLIT_DATE, "sell"]
        .iter()
        .chain(recovery_phrases)
    {
        assert!(
            message.contains(phrase),
            "expected {phrase:?} in: {message}"
        );
    }
    assert!(
        message
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == "3"),
        "expected the sale quantity in: {message}"
    );
}

#[tokio::test]
async fn same_day_split_comes_before_a_sale_in_either_file_order() {
    for (order, rows) in [
        (
            "split before sale",
            [STOCK_BUY, SPLIT_REMOVE_FIVE, SPLIT_ADD_TEN, SELL_EIGHT],
        ),
        (
            "sale before split",
            [STOCK_BUY, SELL_EIGHT, SPLIT_REMOVE_FIVE, SPLIT_ADD_TEN],
        ),
    ] {
        let state = test_state().await;
        let csv = avanza_csv(&rows);
        let shown = preview(&state, AVANZA_PREVIEW, &csv).await;
        let (status, committed) = send_bytes(&state, AVANZA_COMMIT, csv.as_bytes()).await;

        assert_eq!(
            shown["errors"],
            json!([]),
            "{order}, preview: {shown}; commit {status}: {committed}"
        );
        assert_eq!(status, StatusCode::OK, "{order}, commit: {committed}");
        assert_position_is_two(&state).await;
    }
}

// Guard: dates, not file order, decide across days.
#[tokio::test]
async fn sale_on_the_day_before_a_split_is_still_refused() {
    let state = test_state().await;
    let later_split = "2026-01-03;ISK;Split värdepapper;Synthetic Stock;5;;;;;;USD;US0000000001;";
    let csv = avanza_csv(&[later_split, SELL_EIGHT, STOCK_BUY]);
    let shown = preview(&state, AVANZA_PREVIEW, &csv).await;
    preview_error(&shown, SELL_EXCEEDS_POSITION);

    let (status, body) = send_bytes(&state, AVANZA_COMMIT, csv.as_bytes()).await;
    assert_commit_refused(status, &body, SELL_EXCEEDS_POSITION, &shown);
    assert_eq!(get(&state, "/api/transactions").await, json!([]));
    assert_eq!(get(&state, "/api/instruments").await, json!([]));
    let after = preview(&state, AVANZA_PREVIEW, &csv).await;
    assert!(after["replace_candidate_batch_id"].is_null(), "{after}");
    assert!(after["duplicate_of_batch_id"].is_null(), "{after}");
}

#[tokio::test]
async fn refresh_places_a_new_split_before_a_new_same_day_sale() {
    let state = test_state().await;
    let batch_id = first_import(&state, &avanza_csv(&[STOCK_BUY])).await;
    let csv = avanza_csv(&[STOCK_BUY, SELL_EIGHT, SPLIT_DELTA_FIVE]);
    let shown = preview(&state, AVANZA_PREVIEW, &csv).await;
    assert_eq!(shown["replace_candidate_batch_id"], batch_id, "{shown}");
    assert!(shown["refresh"].is_object(), "{shown}");

    let uri = format!("{AVANZA_COMMIT}?mode=replace&replace_batch_id={batch_id}");
    let (status, committed) = send_bytes(&state, &uri, csv.as_bytes()).await;
    assert_eq!(
        shown["errors"],
        json!([]),
        "preview: {shown}; commit {status}: {committed}"
    );
    assert_eq!(status, StatusCode::OK, "refresh commit: {committed}");
    assert_position_is_two(&state).await;
}

#[tokio::test]
async fn sharesight_split_after_a_same_day_sale_comes_first() {
    let state = test_state().await;
    let csv = concat!(
        "Synthetic Portfolio - All Trades Report between 2026-01-01 and 2026-01-02\n",
        "Market,Code,Name,Type,Date,Quantity,Price,Instrument Currency,Cost base per share (SEK),Brokerage,Brokerage Currency,Exchange Rate,Value,,Comments\n",
        "NASDAQ,SYNSTK,Synthetic Stock,Buy,01/01/2026,5,10,USD,0,0,SEK,\"0,100000\",500,All Trades,\n",
        "NASDAQ,SYNSTK,Synthetic Stock,Sell,02/01/2026,−8,10,USD,0,0,SEK,\"0,100000\",−800,All Trades,\n",
        "NASDAQ,SYNSTK,Synthetic Stock,Split,02/01/2026,5,0,USD,0,0,SEK,,0,All Trades,\n",
    );
    let (status, body) = send_bytes(&state, "/api/import/sharesight/commit", csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "Sharesight commit: {body}");
    assert_position_is_two(&state).await;
}

#[tokio::test]
async fn new_split_after_a_stored_same_day_trade_is_refused_in_append() {
    let state = test_state().await;
    let original = avanza_csv(&[BUY_TEN, SELL_THREE]);
    let batch_id = first_import(&state, &original).await;
    let before = get(&state, "/api/transactions").await;
    let csv = avanza_csv(&[SELL_THREE, SPLIT_DELTA_FIVE]);

    let shown = preview(&state, APPEND_PREVIEW, &csv).await;
    let (status, body) = send_bytes(&state, AVANZA_COMMIT, csv.as_bytes()).await;
    assert_commit_refused(status, &body, SPLIT_REFUSAL, &shown);
    assert_split_refusal_message(preview_error(&shown, SPLIT_REFUSAL), LISTED_TRADE_RECOVERY);

    assert_eq!(get(&state, "/api/transactions").await, before);
    let after = preview(&state, APPEND_PREVIEW, &csv).await;
    assert_eq!(after["replace_candidate_batch_id"], batch_id, "{after}");
    assert!(after["duplicate_of_batch_id"].is_null(), "{after}");
}

#[tokio::test]
async fn new_split_after_a_stored_same_day_trade_is_refused_in_refresh() {
    let state = test_state().await;
    let original = avanza_csv(&[BUY_TEN, SELL_THREE]);
    let batch_id = first_import(&state, &original).await;
    let before = get(&state, "/api/transactions").await;
    let csv = avanza_csv(&[BUY_TEN, SELL_THREE, SPLIT_DELTA_FIVE]);

    let shown = preview(&state, AVANZA_PREVIEW, &csv).await;
    assert_eq!(shown["replace_candidate_batch_id"], batch_id, "{shown}");
    assert!(shown["refresh"].is_object(), "{shown}");
    let uri = format!("{AVANZA_COMMIT}?mode=replace&replace_batch_id={batch_id}");
    let (status, body) = send_bytes(&state, &uri, csv.as_bytes()).await;
    assert_commit_refused(status, &body, SPLIT_REFUSAL, &shown);
    assert_split_refusal_message(preview_error(&shown, SPLIT_REFUSAL), LISTED_TRADE_RECOVERY);

    assert_eq!(get(&state, "/api/transactions").await, before);
    let after = preview(&state, APPEND_PREVIEW, &original).await;
    assert_eq!(after["replace_candidate_batch_id"], batch_id, "{after}");
    assert_eq!(after["duplicate_of_batch_id"], batch_id, "{after}");
    let rejected = preview(&state, APPEND_PREVIEW, &csv).await;
    assert!(rejected["duplicate_of_batch_id"].is_null(), "{rejected}");
}

#[tokio::test]
async fn refresh_with_a_split_conflict_asks_to_confirm_removals_then_refuses() {
    let state = test_state().await;
    let extra_buy = "2026-01-02;ISK;Köp;Synthetic Stock;2;10;-200;SEK;0;10;USD;US0000000001;";
    let original = avanza_csv(&[BUY_TEN, extra_buy, SELL_THREE]);
    let batch_id = first_import(&state, &original).await;
    let before = get(&state, "/api/transactions").await;
    let csv = avanza_csv(&[BUY_TEN, SELL_THREE, SPLIT_DELTA_FIVE]);

    let shown = preview(&state, AVANZA_PREVIEW, &csv).await;
    preview_error(&shown, SPLIT_REFUSAL);
    assert_eq!(shown["refresh"]["requires_removal_tick"], true, "{shown}");
    let token = shown["refresh"]["change_token"]
        .as_str()
        .expect("refresh preview change token");
    assert!(!token.is_empty(), "{shown}");

    let uri = format!("{AVANZA_COMMIT}?mode=replace&replace_batch_id={batch_id}");
    let (status, body) = send_bytes(&state, &uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_unconfirmed");
    assert_eq!(get(&state, "/api/transactions").await, before);

    let confirmed_uri = format!("{uri}&confirm_changes={token}");
    let (status, body) = send_bytes(&state, &confirmed_uri, csv.as_bytes()).await;
    assert_commit_refused(status, &body, SPLIT_REFUSAL, &shown);
    assert_eq!(get(&state, "/api/transactions").await, before);
}

#[tokio::test]
async fn split_after_a_hand_entered_same_day_trade_says_to_re_enter_it() {
    let state = test_state().await;
    first_import(&state, &avanza_csv(&[BUY_TEN])).await;
    let ledger = get(&state, "/api/transactions").await;
    let instrument_id = ledger[0]["instrument_id"].as_i64().expect("instrument id");
    let (status, body) = send_json_body(
        &state,
        "POST",
        "/api/transactions",
        json!({
            "instrument_id": instrument_id,
            "type": "Sell",
            "trade_date": SPLIT_DATE,
            "quantity": 3,
            "price": "10",
            "currency": "USD",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "hand-entered sell: {body}");

    let csv = avanza_csv(&[SPLIT_DELTA_FIVE]);
    let shown = preview(&state, APPEND_PREVIEW, &csv).await;
    assert_split_refusal_message(
        preview_error(&shown, SPLIT_REFUSAL),
        &[
            "not in this export",
            "note",
            "details",
            "delet",
            "re-enter",
            "by hand",
            "after the import",
        ],
    );
}
