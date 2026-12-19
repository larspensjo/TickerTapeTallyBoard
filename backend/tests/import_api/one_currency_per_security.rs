use serde_json::json;

use super::{
    avanza_csv, db, send_bytes, send_json, test_state, AppState, StatusCode, Value, STOCK_BUY,
    STOCK_EXTRA, STOCK_ISIN,
};

const APPEND: &str = "/api/import/avanza/commit";
const NEW_BUY_USD: &str =
    "2026-01-05;ISK;Köp;Synthetic Second Stock;5;10;-500;SEK;0;10;USD;US0000000002;";
const NEW_SELL_SEK: &str =
    "2026-01-12;ISK;Sälj;Synthetic Second Stock;2;120;240;SEK;0;;SEK;US0000000002;";
const EUR_ISIN: &str = "DE0000000003";
const EUR_BUY_TEN: &str =
    "2026-01-01;ISK;Köp;Synthetic Dividend Stock;10;5;-550;SEK;0;11;EUR;DE0000000003;";
const USD_DIVIDEND: &str =
    "2026-01-31;ISK;Utdelning;Synthetic Dividend Stock;10;0,50;50;SEK;;10;USD;DE0000000003;";

async fn preview(state: &AppState, csv: &str) -> Value {
    let (status, body) = send_bytes(state, "/api/import/avanza/preview", csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "Avanza preview: {body}");
    body
}

async fn first_import(state: &AppState, rows: &[&str]) -> i64 {
    let (status, body) = send_bytes(state, APPEND, avanza_csv(rows).as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "Avanza first import: {body}");
    body["batch_id"].as_i64().expect("batch id")
}

async fn get(state: &AppState, path: &str) -> Value {
    let (status, body) = send_json(state, "GET", path).await;
    assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
    body
}

fn items<'a>(body: &'a Value, field: &str) -> &'a [Value] {
    body[field].as_array().expect("response array")
}

fn assert_currency_error(preview: &Value, row: u64) {
    assert!(
        items(preview, "errors")
            .iter()
            .any(|error| error["code"] == "currency_mismatch" && error["row"] == row),
        "expected currency_mismatch on CSV row {row}: {preview}"
    );
}

fn assert_currency_refusal(status: StatusCode, body: &Value) {
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "commit: {body}");
    assert_eq!(body["error"]["code"], "currency_mismatch");
}

async fn batch_and_ledger(state: &AppState, batch_id: i64) -> (String, Option<String>, Value) {
    let batch = db::import_batches::find(&state.pool, batch_id)
        .await
        .expect("query import batch")
        .expect("batch exists");
    (
        batch.imported_at,
        batch.raw_file_hash,
        get(state, "/api/transactions").await,
    )
}

#[tokio::test]
async fn one_isin_in_two_currencies_is_refused_in_either_order() {
    let sek_buy = "2026-01-02;ISK;Köp;Synthetic Stock;5;100;-500;SEK;0;;SEK;US0000000001;";
    let mut outcomes = Vec::new();
    for rows in [[STOCK_BUY, sek_buy], [sek_buy, STOCK_BUY]] {
        let state = test_state().await;
        let csv = avanza_csv(&rows);
        let shown = preview(&state, &csv).await;
        let commit = send_bytes(&state, APPEND, csv.as_bytes()).await;
        outcomes.push((state, csv, shown, commit));
    }

    for (state, csv, shown, (status, body)) in outcomes {
        assert_currency_error(&shown, 3);
        assert_currency_refusal(status, &body);
        assert_eq!(get(&state, "/api/instruments").await, json!([]));
        assert_eq!(get(&state, "/api/transactions").await, json!([]));
        let after = preview(&state, &csv).await;
        assert!(after["replace_candidate_batch_id"].is_null(), "{after}");
        assert!(after["duplicate_of_batch_id"].is_null(), "{after}");
    }
}

#[tokio::test]
async fn append_with_only_matched_rows_and_a_warning_defaults_to_deselected() {
    let state = test_state().await;
    first_import(&state, &[STOCK_BUY]).await;
    let unsupported = "2026-01-20;ISK;Unsupported;Synthetic Stock;0;;;SEK;;;;US0000000001;";
    let csv = avanza_csv(&[STOCK_BUY, unsupported]);
    let (status, shown) = send_bytes(
        &state,
        "/api/import/avanza/preview?mode=append",
        csv.as_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    let asset = &items(&shown, "assets")[0];
    assert_eq!(asset["asset_key"], STOCK_ISIN);
    assert_eq!(asset["already_imported_buys"], 1);
    assert_eq!(asset["buys"], 0);
    assert_eq!(asset["warnings"][0]["code"], "unsupported_type");
    assert_eq!(asset["default_selected"], false);
    assert_eq!(asset["skipped_reason"], "no writable rows (all skipped)");
}

#[tokio::test]
async fn append_currency_conflict_on_a_matched_row_stays_deselectable() {
    let state = test_state().await;
    first_import(&state, &[STOCK_BUY]).await;
    let before = get(&state, "/api/transactions").await;
    let matched_in_sek = "2026-01-01;ISK;Köp;Synthetic Stock;5;10;-50;SEK;0;;SEK;US0000000001;";
    let csv = avanza_csv(&[matched_in_sek, NEW_BUY_USD]);
    let (status, shown) = send_bytes(
        &state,
        "/api/import/avanza/preview?mode=append",
        csv.as_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_currency_error(&shown, 2);
    let asset = items(&shown, "assets")
        .iter()
        .find(|asset| asset["asset_key"] == STOCK_ISIN)
        .expect("the conflicting security is listed with selectable assets");
    assert_eq!(asset["already_imported_buys"], 1);
    assert_eq!(asset["buys"], 0);
    assert_eq!(asset["default_selected"], true);
    assert!(asset["skipped_reason"].is_null(), "{asset}");

    let (status, body) = send_bytes(&state, APPEND, csv.as_bytes()).await;
    assert_currency_refusal(status, &body);
    assert_eq!(get(&state, "/api/transactions").await, before);

    let uri = format!("{APPEND}?mode=append&exclude={STOCK_ISIN}");
    let (status, body) = send_bytes(&state, &uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "append with exclusion: {body}");
    assert_eq!(body["counts"]["buys"], 1);
}

#[tokio::test]
async fn refresh_with_one_isin_in_two_currencies_is_refused_in_either_order() {
    let mut outcomes = Vec::new();
    for (first, second) in [(NEW_BUY_USD, NEW_SELL_SEK), (NEW_SELL_SEK, NEW_BUY_USD)] {
        let state = test_state().await;
        let batch_id = first_import(&state, &[STOCK_BUY]).await;
        let before = batch_and_ledger(&state, batch_id).await;
        let instruments = get(&state, "/api/instruments").await;

        let csv = avanza_csv(&[STOCK_BUY, first, second]);
        let shown = preview(&state, &csv).await;
        let uri = format!("{APPEND}?mode=replace&replace_batch_id={batch_id}");
        let commit = send_bytes(&state, &uri, csv.as_bytes()).await;
        outcomes.push((state, batch_id, before, instruments, shown, commit));
    }

    for (state, batch_id, before, instruments, shown, (status, body)) in outcomes {
        assert_eq!(shown["mode"], "refresh", "{shown}");
        assert_eq!(shown["replace_candidate_batch_id"], batch_id);
        assert_currency_error(&shown, 4);
        assert_currency_refusal(status, &body);
        assert_eq!(batch_and_ledger(&state, batch_id).await, before);
        assert_eq!(get(&state, "/api/instruments").await, instruments);
    }
}

#[tokio::test]
async fn currency_conflict_on_an_already_matched_row_is_refused_and_deselectable() {
    let state = test_state().await;
    let batch_id = first_import(&state, &[STOCK_BUY, STOCK_EXTRA]).await;
    let before = get(&state, "/api/transactions").await;
    let matched_in_sek = "2026-01-20;ISK;Köp;Synthetic Stock;3;12;-36;SEK;0;;SEK;US0000000001;";
    let csv = avanza_csv(&[STOCK_BUY, matched_in_sek]);

    let shown = preview(&state, &csv).await;
    assert_eq!(shown["mode"], "refresh", "{shown}");
    assert_currency_error(&shown, 3);
    let asset = items(&shown, "assets")
        .iter()
        .find(|asset| asset["asset_key"] == STOCK_ISIN)
        .unwrap_or_else(|| panic!("the conflicting security must be deselectable: {shown}"));
    assert_eq!(asset["already_imported_buys"], 2);
    assert_eq!(asset["buys"], 0);
    assert!(items(&shown, "already_imported_assets")
        .iter()
        .all(|asset| asset["asset_key"] != STOCK_ISIN));

    let uri = format!("{APPEND}?mode=replace&replace_batch_id={batch_id}&exclude={STOCK_ISIN}");
    let (status, body) = send_bytes(&state, &uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "refresh with exclusion: {body}");
    assert_eq!(get(&state, "/api/transactions").await, before);
}

#[tokio::test]
async fn dividend_in_another_currency_is_accepted_on_a_stored_security() {
    let state = test_state().await;
    let batch_id = first_import(&state, &[EUR_BUY_TEN, STOCK_EXTRA]).await;
    // The rolling export starts after the EUR buy. The other security's buy
    // still supplies the trade required for a refresh.
    let csv = avanza_csv(&[USD_DIVIDEND, STOCK_EXTRA]);

    let shown = preview(&state, &csv).await;
    assert_eq!(shown["mode"], "refresh", "{shown}");
    assert!(
        items(&shown, "errors")
            .iter()
            .all(|error| error["code"] != "currency_mismatch"),
        "{shown}"
    );

    let uri = format!("{APPEND}?mode=replace&replace_batch_id={batch_id}");
    let (status, body) = send_bytes(&state, &uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "dividend refresh: {body}");
    assert_eq!(body["counts"]["dividends"], 1);

    let instruments = get(&state, "/api/instruments").await;
    let instrument = instruments
        .as_array()
        .expect("instruments")
        .iter()
        .find(|instrument| instrument["symbol"] == EUR_ISIN)
        .expect("EUR instrument");
    assert_eq!(instrument["currency"], "EUR");
    let transactions = get(&state, "/api/transactions").await;
    let dividend = transactions
        .as_array()
        .expect("transactions")
        .iter()
        .find(|row| row["type"] == "Dividend")
        .expect("imported dividend");
    assert_eq!(dividend["instrument_id"], instrument["id"]);
    assert_eq!(dividend["currency"], "USD");

    let gains = get(&state, "/api/gains?end_date=2026-01-31").await;
    assert_eq!(gains["base_currency"], "SEK");
    let row = items(&gains, "rows")
        .iter()
        .find(|row| row["instrument"]["id"] == instrument["id"])
        .expect("EUR instrument gains");
    // 10 shares × 0.50 USD per share × 10 SEK/USD.
    assert_eq!(
        row["income_base"],
        json!({"status": "available", "value": "50.00"})
    );
}

#[tokio::test]
async fn dividend_in_another_currency_is_accepted_on_a_new_security_and_does_not_name_it() {
    let state = test_state().await;
    let csv = avanza_csv(&[
        USD_DIVIDEND,
        "2026-01-10;ISK;Köp;Synthetic Dividend Stock;5;6;-330;SEK;0;11;EUR;DE0000000003;",
        "2026-01-01;ISK;Köp;Synthetic Dividend Stock;5;5;-275;SEK;0;11;EUR;DE0000000003;",
    ]);

    let shown = preview(&state, &csv).await;
    assert!(items(&shown, "errors").is_empty(), "{shown}");
    assert_eq!(shown["counts"]["new_instruments"], 1);
    let assets = items(&shown, "assets");
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0]["asset_key"], EUR_ISIN);
    assert_eq!(assets[0]["currency"], "EUR");

    let (status, body) = send_bytes(&state, APPEND, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "first import with dividend: {body}");
    assert_eq!(body["counts"]["dividends"], 1);
    let instruments = get(&state, "/api/instruments").await;
    assert_eq!(instruments.as_array().expect("instruments").len(), 1);
    assert_eq!(instruments[0]["symbol"], EUR_ISIN);
    assert_eq!(instruments[0]["currency"], "EUR");
}

#[tokio::test]
async fn foreign_dividend_on_a_sek_security_is_refused() {
    let state = test_state().await;
    let csv = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synthetic Dividend Stock;5;50;-250;SEK;0;;SEK;DE0000000003;",
        "2026-01-10;ISK;Köp;Synthetic Dividend Stock;5;60;-300;SEK;0;;SEK;DE0000000003;",
        USD_DIVIDEND,
    ]);
    let shown = preview(&state, &csv).await;
    let (status, body) = send_bytes(&state, APPEND, csv.as_bytes()).await;

    assert_currency_error(&shown, 4);
    assert_currency_refusal(status, &body);
    assert_eq!(
        body["error"]["message"],
        "Dividend currency \"USD\" differs from SEK security currency. A SEK security's dividends must be in SEK."
    );
}

#[tokio::test]
async fn dividend_in_a_subunit_currency_is_refused() {
    let state = test_state().await;
    let csv = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synthetic Sterling Stock;5;2;-130;SEK;0;13;GBP;GB0000000004;",
        "2026-01-10;ISK;Utdelning;Synthetic Sterling Stock;5;10;6,50;SEK;;0,13;GBp;GB0000000004;",
    ]);
    let shown = preview(&state, &csv).await;
    let (status, body) = send_bytes(&state, APPEND, csv.as_bytes()).await;

    assert_currency_error(&shown, 3);
    assert_currency_refusal(status, &body);
    assert_eq!(get(&state, "/api/instruments").await, json!([]));
    assert_eq!(get(&state, "/api/transactions").await, json!([]));
}

#[tokio::test]
async fn pounds_and_pence_for_one_isin_are_refused() {
    let state = test_state().await;
    let csv = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synthetic Sterling Stock;5;2;-130;SEK;0;13;GBP;GB0000000004;",
        "2026-01-10;ISK;Köp;Synthetic Sterling Stock;5;200;-130;SEK;0;0,13;GBp;GB0000000004;",
    ]);
    let shown = preview(&state, &csv).await;
    let (status, body) = send_bytes(&state, APPEND, csv.as_bytes()).await;

    assert_currency_error(&shown, 3);
    assert_currency_refusal(status, &body);
}
