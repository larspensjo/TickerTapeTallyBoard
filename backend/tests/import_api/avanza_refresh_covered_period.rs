//! Covered-period Avanza refresh integration tests.
use super::*;

const HEADER: &str = "Datum;Konto;Typ av transaktion;Värdepapper/beskrivning;Antal;Kurs;Belopp;Transaktionsvaluta;Courtage;Valutakurs;Instrumentvaluta;ISIN;Resultat\n";

fn avanza_csv(rows: &[&str]) -> String {
    let mut csv = HEADER.to_owned();
    for row in rows {
        csv.push_str(row);
        csv.push('\n');
    }
    csv
}

fn refresh_uri(batch_id: i64) -> String {
    format!("/api/import/avanza/commit?mode=replace&replace_batch_id={batch_id}")
}

async fn commit_refresh_with_preview_token(
    state: &AppState,
    batch_id: i64,
    csv: &str,
) -> (StatusCode, Value) {
    let preview = preview(state, csv, "").await;
    commit_from_preview(state, batch_id, csv, &preview).await
}

async fn commit_from_preview(
    state: &AppState,
    batch_id: i64,
    csv: &str,
    preview: &Value,
) -> (StatusCode, Value) {
    let excluded = preview["excluded"]
        .as_array()
        .expect("excluded asset keys")
        .iter()
        .map(|key| key.as_str().expect("asset key"))
        .collect::<Vec<_>>()
        .join(",");
    let mut params = vec![("exclude", excluded.as_str())];
    if let Some(token) = preview["refresh"]["change_token"].as_str() {
        params.push(("confirm_changes", token));
    }
    send_refresh(state, batch_id, csv, &params).await
}

async fn send_refresh(
    state: &AppState,
    batch_id: i64,
    csv: &str,
    params: &[(&str, &str)],
) -> (StatusCode, Value) {
    let mut uri = refresh_uri(batch_id);
    if !params.is_empty() {
        let options =
            reqwest::Url::parse_with_params("http://localhost", params).expect("refresh URL");
        uri.push('&');
        uri.push_str(options.query().expect("refresh query"));
    }
    send_bytes(state, &uri, csv.as_bytes()).await
}

async fn preview(state: &AppState, csv: &str, query: &str) -> Value {
    let uri = format!("/api/import/avanza/preview{query}");
    let (status, body) = send_bytes(state, &uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "preview should succeed: {body}");
    body
}

async fn append(state: &AppState, csv: &str) -> Value {
    let (status, body) = send_bytes(state, "/api/import/avanza/commit", csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "append should succeed: {body}");
    body
}

fn batch_id(result: &Value) -> i64 {
    result["batch_id"].as_i64().expect("batch id")
}

fn token(preview: &Value) -> &str {
    preview["refresh"]["change_token"]
        .as_str()
        .expect("change token")
}

async fn ledger(state: &AppState) -> Vec<Value> {
    let (status, body) = send_json(state, "GET", "/api/transactions").await;
    assert_eq!(status, StatusCode::OK);
    body.as_array().expect("transactions").clone()
}

fn transaction_on<'a>(rows: &'a [Value], id: i64, date: &str) -> &'a Value {
    rows.iter()
        .find(|row| row["instrument_id"] == id && row["trade_date"] == date)
        .expect("transaction on date")
}

async fn set_high_conviction(state: &AppState, id: i64) {
    let (status, body) = send_json_body(
        state,
        "PUT",
        &format!("/api/instruments/{id}/conviction"),
        json!({ "conviction": "High" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "setting conviction: {body}");
}

async fn update_transaction(state: &AppState, row: &Value, mut changes: Value) {
    for key in [
        "instrument_id",
        "type",
        "trade_date",
        "quantity",
        "price",
        "currency",
    ] {
        if changes.get(key).is_none() {
            changes[key] = row[key].clone();
        }
    }
    let id = row["id"].as_i64().expect("transaction id");
    let (status, body) =
        send_json_body(state, "PUT", &format!("/api/transactions/{id}"), changes).await;
    assert_eq!(status, StatusCode::OK, "editing transaction: {body}");
}

async fn manual_trade(state: &AppState, id: i64, kind: &str, date: &str, quantity: i64) -> Value {
    let (status, body) = send_json_body(
        state,
        "POST",
        "/api/transactions",
        json!({
            "instrument_id": id,
            "type": kind,
            "trade_date": date,
            "quantity": quantity,
            "price": "13",
            "currency": "USD",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "adding manual trade: {body}");
    body
}

async fn instrument_id(state: &AppState, isin: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM instruments WHERE isin = ?")
        .bind(isin)
        .fetch_one(&state.pool)
        .await
        .expect("instrument id")
}

#[tokio::test]
async fn redated_sale_replaces_its_stale_twin_when_older_history_predates_the_export() {
    let state = test_state().await;
    let first = avanza_csv(&[
        "2025-11-01;ISK;Köp;Synth Alpha;108;100,00;-10800,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-01-01;ISK;Köp;Synth Alpha;20;100,00;-2000,00;USD;0,00;10,00;USD;US0000000001;",
    ]);
    let (status, imported) =
        send_bytes(&state, "/api/import/avanza/commit", first.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");

    let e1 = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Alpha;20;100,00;-2000,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-02-01;ISK;Sälj;Synth Alpha;-8;100,00;800,00;USD;0,00;10,00;USD;US0000000001;",
    ]);
    let (status, _) = send_bytes(&state, &refresh_uri(batch_id), e1.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);

    let e2 = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Alpha;20;100,00;-2000,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-02-04;ISK;Sälj;Synth Alpha;-8;100,00;800,00;USD;0,00;10,00;USD;US0000000001;",
    ]);
    let (status, body) = commit_refresh_with_preview_token(&state, batch_id, &e2).await;
    assert_eq!(status, StatusCode::OK, "refresh should commit: {body}");

    let alpha_id = instrument_id(&state, "US0000000001").await;
    let sells: Vec<String> = sqlx::query_scalar(
        "SELECT trade_date FROM transactions WHERE instrument_id = ? AND type = 'SELL' ORDER BY trade_date",
    )
    .bind(alpha_id)
    .fetch_all(&state.pool)
    .await
    .expect("sell dates");
    assert_eq!(sells, vec!["2026-02-04".to_owned()]);
    let position: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(quantity), 0) FROM transactions WHERE instrument_id = ?",
    )
    .bind(alpha_id)
    .fetch_one(&state.pool)
    .await
    .expect("position");
    assert_eq!(position, 120);
    let pre_window_buy: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM transactions WHERE instrument_id = ? AND trade_date = '2025-11-01'",
    )
    .bind(alpha_id)
    .fetch_one(&state.pool)
    .await
    .expect("pre-window buy count");
    assert_eq!(pre_window_buy, 1);
}

#[tokio::test]
async fn redated_sale_that_closes_the_position_commits_and_leaves_one_sale() {
    let state = test_state().await;
    let first = avanza_csv(&[
        "2025-11-01;ISK;Köp;Synth Beta;5;50,00;-250,00;USD;0,00;10,00;USD;US0000000002;",
        "2026-01-01;ISK;Köp;Synth Beta;3;50,00;-150,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let (status, imported) =
        send_bytes(&state, "/api/import/avanza/commit", first.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");

    let e1 = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Beta;3;50,00;-150,00;USD;0,00;10,00;USD;US0000000002;",
        "2026-02-01;ISK;Sälj;Synth Beta;-8;50,00;400,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let (status, _) = send_bytes(&state, &refresh_uri(batch_id), e1.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);

    let e2 = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Beta;3;50,00;-150,00;USD;0,00;10,00;USD;US0000000002;",
        "2026-02-04;ISK;Sälj;Synth Beta;-8;50,00;400,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let (status, body) = commit_refresh_with_preview_token(&state, batch_id, &e2).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "re-dated full close should commit: {body}"
    );

    let beta_id = instrument_id(&state, "US0000000002").await;
    let sell_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM transactions WHERE instrument_id = ? AND type = 'SELL'",
    )
    .bind(beta_id)
    .fetch_one(&state.pool)
    .await
    .expect("sell count");
    assert_eq!(sell_count, 1);
    let position: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(quantity), 0) FROM transactions WHERE instrument_id = ?",
    )
    .bind(beta_id)
    .fetch_one(&state.pool)
    .await
    .expect("position");
    assert_eq!(position, 0);
}

#[tokio::test]
async fn redated_trade_just_before_the_window_start_is_replaced() {
    let state = test_state().await;
    let first = avanza_csv(&[
        "2025-12-01;ISK;Köp;Synth Gamma;108;100,00;-10800,00;USD;0,00;10,00;USD;US0000000003;",
        "2026-03-07;ISK;Köp;Synth Gamma;20;100,00;-2000,00;USD;0,00;10,00;USD;US0000000003;",
    ]);
    let (status, imported) =
        send_bytes(&state, "/api/import/avanza/commit", first.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");

    let e1 = avanza_csv(&[
        "2026-03-07;ISK;Köp;Synth Gamma;20;100,00;-2000,00;USD;0,00;10,00;USD;US0000000003;",
        "2026-03-05;ISK;Sälj;Synth Gamma;-8;100,00;800,00;USD;0,00;10,00;USD;US0000000003;",
    ]);
    let (status, _) = send_bytes(&state, &refresh_uri(batch_id), e1.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);

    // The old sale is two days before this export's first row; the moved sale is inside it.
    let e2 = avanza_csv(&[
        "2026-03-07;ISK;Köp;Synth Gamma;20;100,00;-2000,00;USD;0,00;10,00;USD;US0000000003;",
        "2026-03-08;ISK;Sälj;Synth Gamma;-8;100,00;800,00;USD;0,00;10,00;USD;US0000000003;",
    ]);
    let (status, body) = commit_refresh_with_preview_token(&state, batch_id, &e2).await;
    assert_eq!(status, StatusCode::OK, "edge re-date should commit: {body}");

    let gamma_id = instrument_id(&state, "US0000000003").await;
    let sell_dates: Vec<String> = sqlx::query_scalar(
        "SELECT trade_date FROM transactions WHERE instrument_id = ? AND type = 'SELL' ORDER BY trade_date",
    )
    .bind(gamma_id)
    .fetch_all(&state.pool)
    .await
    .expect("sell dates");
    assert_eq!(sell_dates, vec!["2026-03-08".to_owned()]);
}

#[tokio::test]
async fn pre_window_rows_of_an_instrument_absent_from_the_export_are_kept() {
    let state = test_state().await;
    let first = avanza_csv(&[
        "2025-11-01;ISK;Köp;Synth Delta;10;20,00;-200,00;USD;0,00;10,00;USD;US0000000004;",
        "2025-11-05;ISK;Sälj;Synth Delta;-2;20,00;40,00;USD;0,00;10,00;USD;US0000000004;",
        "2026-01-10;ISK;Köp;Synth Echo;4;30,00;-120,00;USD;0,00;10,00;USD;US0000000005;",
    ]);
    let (status, imported) =
        send_bytes(&state, "/api/import/avanza/commit", first.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");

    let refresh = avanza_csv(&[
        "2026-02-10;ISK;Köp;Synth Echo;4;30,00;-120,00;USD;0,00;10,00;USD;US0000000005;",
    ]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["refresh"]["kept_untouched_instruments"], 1);
    let (status, body) = send_bytes(&state, &refresh_uri(batch_id), refresh.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "refresh should commit: {body}");

    let delta_id = instrument_id(&state, "US0000000004").await;
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT trade_date, type, quantity FROM transactions WHERE instrument_id = ? ORDER BY trade_date",
    )
    .bind(delta_id)
    .fetch_all(&state.pool)
    .await
    .expect("unmentioned instrument rows");
    assert_eq!(
        rows,
        vec![
            ("2025-11-01".to_owned(), "BUY".to_owned(), 10),
            ("2025-11-05".to_owned(), "SELL".to_owned(), -2)
        ]
    );
}

#[tokio::test]
async fn held_position_without_activity_in_the_export_keeps_its_history() {
    let state = test_state().await;
    let first = avanza_csv(&[
        "2026-02-10;ISK;Köp;Synth Foxtrot;7;40,00;-280,00;USD;0,00;10,00;USD;US0000000006;",
        "2026-01-01;ISK;Köp;Synth Echo;4;30,00;-120,00;USD;0,00;10,00;USD;US0000000005;",
        "2026-03-01;ISK;Sälj;Synth Echo;-1;30,00;30,00;USD;0,00;10,00;USD;US0000000005;",
    ]);
    let (status, imported) =
        send_bytes(&state, "/api/import/avanza/commit", first.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");

    let refresh = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Echo;4;30,00;-120,00;USD;0,00;10,00;USD;US0000000005;",
        "2026-03-01;ISK;Sälj;Synth Echo;-1;30,00;30,00;USD;0,00;10,00;USD;US0000000005;",
    ]);
    let (status, body) = send_bytes(&state, &refresh_uri(batch_id), refresh.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "refresh should commit: {body}");

    let foxtrot_id = instrument_id(&state, "US0000000006").await;
    let position: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(quantity), 0) FROM transactions WHERE instrument_id = ?",
    )
    .bind(foxtrot_id)
    .fetch_one(&state.pool)
    .await
    .expect("held position");
    assert_eq!(position, 7);
}

#[tokio::test]
async fn deselected_instrument_keeps_all_its_batch_rows() {
    let state = test_state().await;
    let file = avanza_csv(&[
        ALPHA_BUY,
        "2026-01-03;ISK;Köp;Synth Alpha;2;10;-20;USD;0;10;USD;US0000000001;",
        "2026-01-02;ISK;Köp;Synth Beta;3;20,00;-60,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let (status, imported) = send_bytes(&state, "/api/import/avanza/commit", file.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");

    let refresh = avanza_csv(&[
        ALPHA_BUY,
        "2026-01-02;ISK;Köp;Synth Beta;3;20,00;-60,00;USD;0,00;10,00;USD;US0000000002;",
        "2026-01-04;ISK;Köp;Synth Gamma;3;20;-60;USD;0;10;USD;US0000000003;",
    ]);
    let shown = preview(&state, &refresh, "?exclude=US0000000001").await;
    assert_eq!(shown["refresh"]["kept_untouched_instruments"], 1);
    let uri = format!("{}&exclude=US0000000001", refresh_uri(batch_id));
    let (status, body) = send_bytes(&state, &uri, refresh.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "refresh should commit: {body}");

    let alpha_id = instrument_id(&state, "US0000000001").await;
    let alpha_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM transactions WHERE instrument_id = ? AND import_batch_id = ?",
    )
    .bind(alpha_id)
    .bind(batch_id)
    .fetch_one(&state.pool)
    .await
    .expect("deselected rows");
    assert_eq!(alpha_rows, 2);
}

#[tokio::test]
async fn excluded_asset_with_dependent_manual_sell_is_left_untouched() {
    let state = test_state().await;
    let file = avanza_csv(&[
        "2026-05-01;ISK;Köp;Synth Alpha;5;10,00;-50,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-05-05;ISK;Sälj;Synth Alpha;-2;10,00;20,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-05-01;ISK;Köp;Synth Beta;2;20,00;-40,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let (status, imported) = send_bytes(&state, "/api/import/avanza/commit", file.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");
    let alpha_id = instrument_id(&state, "US0000000001").await;

    let (status, _) = send_json_body(
        &state,
        "POST",
        "/api/transactions",
        serde_json::json!({
            "instrument_id": alpha_id,
            "type": "Sell",
            "trade_date": "2026-05-10",
            "quantity": 3,
            "price": "10",
            "currency": "USD"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let refresh = avanza_csv(&[
        "2026-05-05;ISK;Sälj;Synth Alpha;-2;10,00;20,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-05-01;ISK;Köp;Synth Beta;2;20,00;-40,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let uri = format!("{}&exclude=US0000000001", refresh_uri(batch_id));
    let (status, body) = send_bytes(&state, &uri, refresh.as_bytes()).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "excluded ledger should remain valid: {body}"
    );

    let alpha_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM transactions WHERE instrument_id = ? AND import_batch_id = ?",
    )
    .bind(alpha_id)
    .bind(batch_id)
    .fetch_one(&state.pool)
    .await
    .expect("Alpha batch rows");
    assert_eq!(alpha_rows, 2);
}

#[tokio::test]
async fn hand_entered_transaction_inside_the_window_survives_refresh() {
    let state = test_state().await;
    let file = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Alpha;5;10,00;-50,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-01-01;ISK;Köp;Synth Beta;2;20,00;-40,00;USD;0,00;10,00;USD;US0000000002;",
        "2026-03-01;ISK;Köp;Synth Alpha;3;10,00;-30,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-05-20;ISK;Köp;Synth Beta;1;20,00;-20,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let (status, imported) = send_bytes(&state, "/api/import/avanza/commit", file.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");
    let alpha_id = instrument_id(&state, "US0000000001").await;

    let (status, manual) = send_json_body(
        &state,
        "POST",
        "/api/transactions",
        serde_json::json!({
            "instrument_id": alpha_id,
            "type": "Buy",
            "trade_date": "2026-03-10",
            "quantity": 2,
            "price": "11",
            "currency": "USD"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let manual_id = manual["id"].as_i64().expect("manual transaction id");

    let refresh = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Alpha;5;10,00;-50,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-01-01;ISK;Köp;Synth Beta;2;20,00;-40,00;USD;0,00;10,00;USD;US0000000002;",
        "2026-05-20;ISK;Köp;Synth Beta;1;20,00;-20,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let preview = preview(&state, &refresh, "").await;
    assert_eq!(preview["refresh"]["removal_count"], 1);
    assert_eq!(
        preview["refresh"]["removals"][0]["trade_date"],
        "2026-03-01"
    );
    assert!(!token(&preview).is_empty());
    let (status, body) = commit_from_preview(&state, batch_id, &refresh, &preview).await;
    assert_eq!(status, StatusCode::OK, "refresh should commit: {body}");

    let (status, body) = send_json(&state, "GET", "/api/transactions").await;
    assert_eq!(status, StatusCode::OK);
    let transactions = body.as_array().expect("transaction list");
    assert!(
        transactions
            .iter()
            .any(|row| row["id"].as_i64() == Some(manual_id)),
        "manual transaction {manual_id} should survive refresh"
    );
}

#[tokio::test]
async fn export_row_matching_a_hand_entered_row_is_not_inserted() {
    let state = test_state().await;
    let initial = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Gamma;5;10,00;-50,00;USD;0,00;10,00;USD;US0000000003;",
    ]);
    let (status, imported) =
        send_bytes(&state, "/api/import/avanza/commit", initial.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");
    let gamma_id = instrument_id(&state, "US0000000003").await;

    let (status, manual) = send_json_body(
        &state,
        "POST",
        "/api/transactions",
        serde_json::json!({
            "instrument_id": gamma_id,
            "type": "Buy",
            "trade_date": "2026-01-05",
            "quantity": 2,
            "price": "12",
            "currency": "USD"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let manual_id = manual["id"].as_i64().expect("manual transaction id");

    let refresh = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Gamma;5;10,00;-50,00;USD;0,00;10,00;USD;US0000000003;",
        "2026-01-05;ISK;Köp;Synth Gamma;2;12,00;-24,00;USD;0,00;10,00;USD;US0000000003;",
    ]);
    let (preview_status, preview) =
        send_bytes(&state, "/api/import/avanza/preview", refresh.as_bytes()).await;
    assert_eq!(preview_status, StatusCode::OK);
    // A fully matched asset is listed under already_imported_assets, a partly new one
    // under assets; either way its matched rows are counted as already imported.
    let gamma = ["assets", "already_imported_assets"]
        .iter()
        .flat_map(|list| preview[*list].as_array().expect("preview asset list"))
        .find(|asset| asset["asset_key"] == "US0000000003")
        .expect("gamma preview asset");
    assert_eq!(gamma["already_imported_buys"], 2);

    let (status, body) = send_bytes(&state, &refresh_uri(batch_id), refresh.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "refresh should commit: {body}");
    let matching_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM transactions WHERE instrument_id = ? AND trade_date = '2026-01-05' AND quantity = 2",
    )
    .bind(gamma_id)
    .fetch_one(&state.pool)
    .await
    .expect("matching rows");
    assert_eq!(matching_rows, 1);
    let manual_still_exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM transactions WHERE id = ? AND import_batch_id IS NULL",
    )
    .bind(manual_id)
    .fetch_one(&state.pool)
    .await
    .expect("manual row");
    assert_eq!(manual_still_exists, 1);
}

#[tokio::test]
async fn edited_imported_row_keeps_its_id_and_edits() {
    let state = test_state().await;
    let file = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Delta;5;10,00;-50,00;USD;0,00;10,00;USD;US0000000004;",
    ]);
    let (status, imported) = send_bytes(&state, "/api/import/avanza/commit", file.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");
    let delta_id = instrument_id(&state, "US0000000004").await;
    let row_id: i64 = sqlx::query_scalar(
        "SELECT id FROM transactions WHERE instrument_id = ? AND import_batch_id = ?",
    )
    .bind(delta_id)
    .bind(batch_id)
    .fetch_one(&state.pool)
    .await
    .expect("imported transaction id");

    let (status, _) = send_json_body(
        &state,
        "PUT",
        &format!("/api/transactions/{row_id}"),
        serde_json::json!({
            "instrument_id": delta_id,
            "type": "Buy",
            "trade_date": "2026-01-01",
            "quantity": 5,
            "price": "10",
            "currency": "USD",
            "fx_rate_to_base": "9.5",
            "brokerage": "3.5",
            "note": "synthetic edit"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = send_bytes(&state, &refresh_uri(batch_id), file.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "refresh should commit: {body}");
    type EditedRow = (Option<String>, Option<String>, Option<String>, i64);
    let preserved: Option<EditedRow> = sqlx::query_as(
        "SELECT note, fx_rate_to_base, brokerage, id FROM transactions WHERE id = ?",
    )
    .bind(row_id)
    .fetch_optional(&state.pool)
    .await
    .expect("edited transaction");
    let (note, fx, brokerage, same_id) = preserved.expect("edited row remains");
    assert_eq!(note.as_deref(), Some("synthetic edit"));
    assert_eq!(fx.as_deref(), Some("9.5"));
    assert_eq!(brokerage.as_deref(), Some("3.5"));
    assert_eq!(same_id, row_id);
    let row_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM transactions WHERE instrument_id = ? AND import_batch_id = ?",
    )
    .bind(delta_id)
    .bind(batch_id)
    .fetch_one(&state.pool)
    .await
    .expect("edited row count");
    assert_eq!(row_count, 1);
}

#[tokio::test]
async fn refresh_from_a_header_only_export_is_refused() {
    let state = test_state().await;
    let first = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Echo;5;10,00;-50,00;USD;0,00;10,00;USD;US0000000005;",
    ]);
    let (status, imported) =
        send_bytes(&state, "/api/import/avanza/commit", first.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");
    let before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM transactions WHERE import_batch_id = ?")
            .bind(batch_id)
            .fetch_one(&state.pool)
            .await
            .expect("batch rows before");

    let (status, body) = send_bytes(&state, &refresh_uri(batch_id), HEADER.as_bytes()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["code"], "refresh_no_dated_rows");
    let after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM transactions WHERE import_batch_id = ?")
            .bind(batch_id)
            .fetch_one(&state.pool)
            .await
            .expect("batch rows after");
    assert_eq!(after, before);
}

const ALPHA: &str = "US0000000001";
const BETA: &str = "US0000000002";
const FUND: &str = "US0000000007";
const ALPHA_BUY: &str = "2026-01-01;ISK;Köp;Synth Alpha;5;10;-50;USD;0;10;USD;US0000000001;";
const ALPHA_EXTRA: &str = "2026-01-20;ISK;Köp;Synth Alpha;3;12;-36;USD;0;10;USD;US0000000001;";
const BETA_BUY: &str = "2026-02-01;ISK;Köp;Synth Beta;4;20;-80;USD;0;10;USD;US0000000002;";
const FUND_OLD: &str = "2026-01-10;ISK;Köp;Synth Fund;3;20;-60;USD;0;10;USD;US0000000007;";
const FUND_SKIPPED: &str = "2026-01-30;ISK;Köp;Synth Fund;1,5;20;-30;USD;0;10;USD;US0000000007;";
const ALPHA_TEN: &str = "2026-01-01;ISK;Köp;Synth Alpha;10;10;-100;USD;0;10;USD;US0000000001;";
const ALPHA_SALE_SIX: &str = "2026-01-21;ISK;Sälj;Synth Alpha;-6;20;120;USD;0;10;USD;US0000000001;";
const ALPHA_SALE_SIX_MOVED: &str =
    "2026-01-24;ISK;Sälj;Synth Alpha;-6;20;120;USD;0;10;USD;US0000000001;";
const ALPHA_UNSETTLED: &str = "2026-01-01;ISK;Köp;Synth Alpha;5;10;;USD;;;USD;US0000000001;";
const ALPHA_SETTLED: &str = "2026-01-01;ISK;Köp;Synth Alpha;5;10;-500;SEK;2;10;USD;US0000000001;";

async fn transaction_snapshot(state: &AppState, id: i64) -> (String, Option<String>, Vec<Value>) {
    let batch = db::import_batches::find(&state.pool, id)
        .await
        .expect("query import batch")
        .expect("batch exists");
    (batch.imported_at, batch.raw_file_hash, ledger(state).await)
}

#[tokio::test]
async fn unrecognised_in_window_removal_requires_confirmation() {
    let state = test_state().await;
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_BUY, ALPHA_EXTRA, BETA_BUY])).await);
    let before = transaction_snapshot(&state, id).await;
    let refresh = avanza_csv(&[ALPHA_BUY, BETA_BUY]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["refresh"]["requires_removal_tick"], true);
    assert_eq!(shown["refresh"]["removal_count"], 1);
    assert_eq!(shown["refresh"]["removals"][0]["asset_key"], ALPHA);
    assert_eq!(shown["refresh"]["removals"][0]["trade_date"], "2026-01-20");

    let (status, body) = send_refresh(&state, id, &refresh, &[]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_unconfirmed");
    assert_eq!(transaction_snapshot(&state, id).await, before);

    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["removed"], 1);
    assert_eq!(ledger(&state).await.len(), before.2.len() - 1);
}

#[tokio::test]
async fn empty_confirm_changes_is_treated_as_absent() {
    let state = test_state().await;
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_BUY, ALPHA_EXTRA, BETA_BUY])).await);
    let before = transaction_snapshot(&state, id).await;
    let refresh = avanza_csv(&[ALPHA_BUY, BETA_BUY]);

    let (status, body) = send_refresh(&state, id, &refresh, &[("confirm_changes", "")]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_unconfirmed");
    assert_eq!(transaction_snapshot(&state, id).await, before);
}

#[tokio::test]
async fn stale_preview_is_rejected_after_an_in_place_edit() {
    let state = test_state().await;
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_BUY, ALPHA_EXTRA, BETA_BUY])).await);
    let alpha = instrument_id(&state, ALPHA).await;
    let refresh = avanza_csv(&[ALPHA_BUY, BETA_BUY]);
    let shown = preview(&state, &refresh, "").await;
    let rows = ledger(&state).await;
    let old = transaction_on(&rows, alpha, "2026-01-20");
    update_transaction(&state, old, json!({ "quantity": 4 })).await;
    let before = transaction_snapshot(&state, id).await;
    assert_eq!(
        transaction_on(&before.2, alpha, "2026-01-20")["id"],
        old["id"]
    );

    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_changed");
    assert_eq!(transaction_snapshot(&state, id).await, before);
}

#[tokio::test]
async fn redate_inferred_after_preview_is_rejected() {
    let state = test_state().await;
    let old = "2025-12-20;ISK;Köp;Synth Alpha;2;18;-36;USD;0;10;USD;US0000000001;";
    let new = "2026-01-02;ISK;Köp;Synth Alpha;2;18;-36;USD;0;10;USD;US0000000001;";
    let id = batch_id(
        &append(
            &state,
            &avanza_csv(&[old, ALPHA_BUY, ALPHA_EXTRA, BETA_BUY]),
        )
        .await,
    );
    let alpha = instrument_id(&state, ALPHA).await;
    let refresh = avanza_csv(&[ALPHA_BUY, new, BETA_BUY]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["refresh"]["redated"], json!([]));
    assert_eq!(shown["refresh"]["removal_count"], 1);
    let rows = ledger(&state).await;
    update_transaction(
        &state,
        transaction_on(&rows, alpha, "2025-12-20"),
        json!({ "trade_date": "2025-12-31", "fx_rate_to_base": "10" }),
    )
    .await;
    let updated = preview(&state, &refresh, "").await;
    assert_eq!(updated["refresh"]["redated"][0]["old_date"], "2025-12-31");
    let before = transaction_snapshot(&state, id).await;

    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_changed");
    assert_eq!(transaction_snapshot(&state, id).await, before);
}

#[tokio::test]
async fn closing_choice_is_checked_inside_the_write() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

    let checkouts_until_sell = Arc::new(AtomicUsize::new(0));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .before_acquire({
            let checkouts_until_sell = Arc::clone(&checkouts_until_sell);
            move |conn, _| {
                let last_checkout = checkouts_until_sell
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| count.checked_sub(1))
                    == Ok(1);
                Box::pin(async move {
                    if last_checkout {
                        sqlx::query(
                            "INSERT INTO transactions (instrument_id, type, trade_date, quantity, price, currency) \
                             SELECT id, 'SELL', '2026-02-02', -5, '13', 'USD' FROM instruments WHERE isin = ?",
                        )
                        .bind(ALPHA)
                        .execute(conn)
                        .await?;
                    }
                    Ok(true)
                })
            }
        })
        .connect_with(SqliteConnectOptions::new().filename(":memory:").foreign_keys(true))
        .await
        .expect("test pool");
    db::migrate(&pool).await.expect("test migrations");
    let state = AppState::new(pool, test_state().await.market_data);
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_BUY, ALPHA_EXTRA, BETA_BUY])).await);
    let alpha = instrument_id(&state, ALPHA).await;
    set_high_conviction(&state, alpha).await;
    let refresh = avanza_csv(&[ALPHA_BUY, BETA_BUY]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["conviction_close_positions"], json!([]));
    let before = transaction_snapshot(&state, id).await;

    // The commit makes exactly one pool checkout before BEGIN IMMEDIATE.
    // Add the manual sale on the writer's checkout without changing the removal token.
    checkouts_until_sell.store(2, Ordering::SeqCst);
    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "conviction_choice_required");
    assert_eq!(
        body["error"]["details"]["closing_positions"][0]["asset_key"],
        ALPHA
    );
    let after = transaction_snapshot(&state, id).await;
    assert_eq!((&after.0, &after.1), (&before.0, &before.1));
    assert_eq!(after.2.len(), before.2.len() + 1);
    assert!(before.2.iter().all(|row| after.2.contains(row)));
    assert_eq!(
        transaction_on(&after.2, alpha, "2026-02-02")["import_batch_id"],
        Value::Null
    );

    let (status, body) = send_refresh(
        &state,
        id,
        &refresh,
        &[
            ("confirm_changes", token(&shown)),
            ("conviction_keep", ALPHA),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

async fn locked_fund_refresh(state: &AppState) -> (i64, String) {
    let first = avanza_csv(&[ALPHA_BUY, ALPHA_EXTRA, FUND_OLD, BETA_BUY]);
    let result = append(state, &first).await;
    let refresh = avanza_csv(&[ALPHA_BUY, FUND_SKIPPED, BETA_BUY]);
    (batch_id(&result), refresh)
}

#[tokio::test]
async fn parameterless_preview_applies_and_echoes_the_default_exclusion() {
    let state = test_state().await;
    let (_, refresh) = locked_fund_refresh(&state).await;
    let defaults = preview(&state, &refresh, "").await;
    let explicit = preview(&state, &refresh, "?exclude=US0000000007").await;
    let all_selected = preview(&state, &refresh, "?exclude=").await;
    assert_eq!(defaults["mode"], "refresh");
    assert_eq!(defaults["excluded"], json!([FUND]));
    assert_eq!(explicit["excluded"], defaults["excluded"]);
    assert_eq!(defaults["refresh"]["removal_count"], 1);
    assert_eq!(all_selected["refresh"]["removal_count"], 2);
    assert_eq!(token(&defaults), token(&explicit));
    assert_ne!(token(&defaults), token(&all_selected));

    let append_defaults = preview(&state, &refresh, "?mode=append").await;
    assert_eq!(append_defaults["excluded"], json!([FUND]));
    let append_selected = preview(
        &state,
        &refresh,
        "?mode=append&exclude=US0000000007,US0000000001,US0000000007",
    )
    .await;
    assert_eq!(append_selected["excluded"], json!([ALPHA, FUND]));

    for shown in [&defaults, &explicit, &append_defaults] {
        assert_eq!(shown["counts"]["rows"], 2);
        assert_eq!(shown["counts"]["buys"], 2);
        assert_eq!(shown["counts"]["skipped"], 0);
    }
    assert_eq!(all_selected["counts"]["rows"], 3);
    assert_eq!(all_selected["counts"]["buys"], 3);
    assert_eq!(all_selected["counts"]["skipped"], 1);
    assert_eq!(append_selected["counts"]["rows"], 1);
    assert_eq!(append_selected["counts"]["buys"], 1);
    assert_eq!(append_selected["counts"]["skipped"], 0);
}

#[tokio::test]
async fn append_preview_keeps_excluded_assets_in_export_order_with_notes() {
    let state = test_state().await;
    let fund_warning = "2026-01-31;ISK;Insättning;Synth Fund;0;;75;USD;;;USD;US0000000007;";
    let bad_buy = "2026-01-31;ISK;Köp;Synth Gamma;1;;-20;USD;0;10;USD;US0000000003;";
    let csv = avanza_csv(&[ALPHA_BUY, FUND_SKIPPED, fund_warning, bad_buy, BETA_BUY]);
    let defaults = preview(&state, &csv, "?mode=append").await;
    let explicit = preview(
        &state,
        &csv,
        "?mode=append&exclude=US0000000007,US0000000003",
    )
    .await;

    assert_eq!(defaults["excluded"], json!([FUND]));
    for shown in [&defaults, &explicit] {
        let assets = shown["assets"].as_array().expect("assets");
        let keys: Vec<_> = assets
            .iter()
            .map(|asset| asset["asset_key"].as_str().expect("asset key"))
            .collect();
        assert_eq!(keys, [ALPHA, FUND, "US0000000003", BETA]);
        assert_eq!(assets[1]["warnings"][0]["code"], "unsupported_type");
        assert_eq!(assets[2]["errors"][0]["code"], "price_required");
    }
    assert_eq!(explicit["counts"]["errors"], 0);
    assert!(explicit["warnings"]
        .as_array()
        .expect("warnings")
        .iter()
        .all(|warning| warning["code"] != "unsupported_type"));
}

#[tokio::test]
async fn first_preview_and_commit_agree_on_the_deselected_set() {
    let state = test_state().await;
    let (id, refresh) = locked_fund_refresh(&state).await;
    let fund = instrument_id(&state, FUND).await;
    let alpha = instrument_id(&state, ALPHA).await;
    let before = ledger(&state).await;
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["excluded"], json!([FUND]));
    assert_eq!(shown["refresh"]["removal_count"], 1);
    assert!(!token(&shown).is_empty());

    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["removed"], 1);
    let after = ledger(&state).await;
    assert_eq!(
        transaction_on(&before, fund, "2026-01-10"),
        transaction_on(&after, fund, "2026-01-10")
    );
    assert!(!after
        .iter()
        .any(|row| row["instrument_id"] == alpha && row["trade_date"] == "2026-01-20"));
}

#[tokio::test]
async fn deselecting_one_of_two_instruments_with_removals_commits_the_other() {
    let state = test_state().await;
    let beta_extra = "2026-01-22;ISK;Köp;Synth Beta;2;21;-42;USD;0;10;USD;US0000000002;";
    let first = avanza_csv(&[ALPHA_BUY, ALPHA_EXTRA, BETA_BUY, beta_extra]);
    let id = batch_id(&append(&state, &first).await);
    let refresh = avanza_csv(&[ALPHA_BUY, BETA_BUY]);
    let full = preview(&state, &refresh, "").await;
    let partial = preview(&state, &refresh, "?exclude=US0000000001").await;
    assert_eq!(full["refresh"]["removal_count"], 2);
    assert_eq!(partial["excluded"], json!([ALPHA]));
    assert_eq!(partial["refresh"]["removal_count"], 1);
    assert_eq!(partial["refresh"]["removals"][0]["asset_key"], BETA);
    let before = transaction_snapshot(&state, id).await;

    let (status, body) = send_refresh(
        &state,
        id,
        &refresh,
        &[("confirm_changes", token(&full)), ("exclude", ALPHA)],
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_changed");
    assert_eq!(transaction_snapshot(&state, id).await, before);

    let (status, body) = commit_from_preview(&state, id, &refresh, &partial).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["removed"], 1);
    let after = ledger(&state).await;
    let alpha = instrument_id(&state, ALPHA).await;
    assert_eq!(
        transaction_on(&after, alpha, "2026-01-20"),
        transaction_on(&before.2, alpha, "2026-01-20")
    );
    assert!(!after.iter().any(|row| row["trade_date"] == "2026-01-22"));
}

fn assert_asset_is_selectable(preview: &Value, key: &str, change_count: &str) {
    let asset = preview["assets"]
        .as_array()
        .expect("assets")
        .iter()
        .find(|asset| asset["asset_key"] == key)
        .expect("asset to select");
    assert_eq!(asset["has_proposed_change"], true);
    assert_eq!(asset["default_selected"], true);
    assert_eq!(asset[change_count], 1);
    assert_eq!(asset["buys"], 0);
    assert!(!preview["already_imported_assets"]
        .as_array()
        .expect("matched assets")
        .iter()
        .any(|asset| asset["asset_key"] == key));
}

#[tokio::test]
async fn instrument_with_only_a_removal_or_fill_is_selectable() {
    let state = test_state().await;
    let first = avanza_csv(&[ALPHA_BUY, ALPHA_EXTRA, BETA_BUY]);
    append(&state, &first).await;
    let removal = preview(&state, &avanza_csv(&[ALPHA_BUY, BETA_BUY]), "").await;
    assert_asset_is_selectable(&removal, ALPHA, "will_remove");

    let state = test_state().await;
    append(&state, &avanza_csv(&[ALPHA_UNSETTLED])).await;
    let fill = preview(&state, &avanza_csv(&[ALPHA_SETTLED]), "").await;
    assert_asset_is_selectable(&fill, ALPHA, "filled");
}

#[tokio::test]
async fn append_escape_hatch_uses_its_own_preview() {
    let state = test_state().await;
    let first = append(&state, &avanza_csv(&[ALPHA_BUY])).await;
    let other_account = BETA_BUY.replace(";ISK;", ";Test Savings;");
    let refresh = avanza_csv(&[ALPHA_BUY, &other_account]);
    let replace = preview(&state, &refresh, "").await;
    assert_eq!(replace["mode"], "refresh");
    assert_eq!(
        replace["refresh"]["refusal"]["code"],
        "refresh_account_unclear"
    );
    let append_preview = preview(&state, &refresh, "?mode=append").await;
    assert_eq!(append_preview["mode"], "append");
    assert_eq!(append_preview["refresh"], Value::Null);
    assert_eq!(append_preview["errors"], json!([]));

    let (status, body) = send_bytes(
        &state,
        "/api/import/avanza/commit?mode=append",
        refresh.as_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_ne!(body["batch_id"], first["batch_id"]);
    assert_eq!(ledger(&state).await.len(), 2);
}

#[tokio::test]
async fn invalid_refresh_is_rejected_atomically() {
    let state = test_state().await;
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_BUY, ALPHA_EXTRA, BETA_BUY])).await);
    let alpha = instrument_id(&state, ALPHA).await;
    manual_trade(&state, alpha, "Sell", "2026-02-03", 6).await;
    let before = transaction_snapshot(&state, id).await;
    let beta_new = "2026-02-02;ISK;Köp;Synth Beta;2;20;-40;USD;0;10;USD;US0000000002;";
    let refresh = avanza_csv(&[ALPHA_BUY, BETA_BUY, beta_new]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["refresh"]["removal_count"], 1);
    assert_eq!(shown["errors"][0]["code"], "sell_exceeds_position");
    assert!(!token(&shown).is_empty());

    let (status, body) = send_refresh(&state, id, &refresh, &[]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_unconfirmed");

    let (status, body) = send_refresh(&state, id, &refresh, &[("confirm_changes", "stale")]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_changed");

    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "sell_exceeds_position");
    assert_eq!(transaction_snapshot(&state, id).await, before);
}

#[tokio::test]
async fn twin_left_by_an_earlier_refresh_is_listed_and_removed_on_confirmation() {
    let state = test_state().await;
    let first = avanza_csv(&[
        ALPHA_TEN,
        ALPHA_EXTRA,
        ALPHA_SALE_SIX,
        ALPHA_SALE_SIX_MOVED,
        BETA_BUY,
    ]);
    let id = batch_id(&append(&state, &first).await);
    let refresh = avanza_csv(&[ALPHA_TEN, ALPHA_EXTRA, ALPHA_SALE_SIX_MOVED, BETA_BUY]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["refresh"]["redated"], json!([]));
    assert_eq!(shown["refresh"]["removal_count"], 1);
    assert_eq!(shown["refresh"]["removals"][0]["trade_date"], "2026-01-21");
    assert_eq!(
        shown["refresh"]["removals"][0]["labels"],
        json!(["likely left by an earlier re-date"]),
    );
    let (status, body) = send_refresh(&state, id, &refresh, &[]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_unconfirmed");

    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = ledger(&state).await;
    let surviving_sales: Vec<_> = rows.iter().filter(|row| row["type"] == "Sell").collect();
    assert_eq!(surviving_sales.len(), 1);
    assert_eq!(surviving_sales[0]["trade_date"], "2026-01-24");
}

#[tokio::test]
async fn genuine_repeat_purchase_across_the_window_start_is_kept() {
    let state = test_state().await;
    let old = "2025-12-30;ISK;Köp;Synth Alpha;5;9;-45;USD;;;USD;US0000000001;";
    let id = batch_id(&append(&state, &avanza_csv(&[old])).await);
    let refresh = avanza_csv(&[ALPHA_BUY]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["refresh"]["redated"], json!([]));
    assert_eq!(shown["refresh"]["change_token"], Value::Null);
    assert_eq!(shown["refresh"]["kept_out_of_period"], 1);

    let (status, body) = send_refresh(&state, id, &refresh, &[]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = ledger(&state).await;
    let alpha = instrument_id(&state, ALPHA).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(transaction_on(&rows, alpha, "2025-12-30")["quantity"], 5);
    assert_eq!(transaction_on(&rows, alpha, "2026-01-01")["quantity"], 5);
}

#[tokio::test]
async fn restated_dividend_needs_confirmation_and_is_labelled() {
    let state = test_state().await;
    let old = "2026-01-20;ISK;Utdelning;Synth Alpha;5;2;10;USD;;10;USD;US0000000001;";
    let new = "2026-01-23;ISK;Utdelning;Synth Alpha;5;2;10;USD;;10;USD;US0000000001;";
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_BUY, old, BETA_BUY])).await);
    let alpha = instrument_id(&state, ALPHA).await;
    let before = ledger(&state).await;
    let refresh = avanza_csv(&[ALPHA_BUY, new, BETA_BUY]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["refresh"]["redated"], json!([]));
    assert_eq!(shown["refresh"]["requires_removal_tick"], true);
    assert_eq!(shown["refresh"]["removal_count"], 1);
    assert_eq!(
        shown["refresh"]["removals"][0]["labels"],
        json!(["dividend re-stated by Avanza"])
    );

    let (status, body) = send_refresh(&state, id, &refresh, &[]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_unconfirmed");
    assert_eq!(ledger(&state).await, before);
    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["counts"]["dividends"], 1);
    let after = ledger(&state).await;
    assert_ne!(
        transaction_on(&after, alpha, "2026-01-23")["id"],
        transaction_on(&before, alpha, "2026-01-20")["id"],
    );
    assert!(!after.iter().any(|row| row["trade_date"] == "2026-01-20"));
}

#[tokio::test]
async fn batch_row_delete_never_touches_a_row_outside_the_batch() {
    let state = test_state().await;
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_BUY])).await);
    let alpha = instrument_id(&state, ALPHA).await;
    let manual = manual_trade(&state, alpha, "Buy", "2026-01-08", 2).await;
    let manual_id = manual["id"].as_i64().expect("manual row id");
    let mut tx = state.pool.begin().await.expect("begin delete");
    let result = db::transactions::delete_batch_row_in_tx(&mut tx, id, manual_id).await;
    tx.commit().await.expect("commit delete attempt");
    assert!(matches!(
        result,
        Err(db::RepoError::Sqlx(sqlx::Error::RowNotFound))
    ));
    assert!(ledger(&state)
        .await
        .iter()
        .any(|row| row["id"] == manual_id));
}

#[tokio::test]
async fn preview_removal_count_equals_rows_the_commit_removes() {
    let state = test_state().await;
    let first = avanza_csv(&[ALPHA_TEN, ALPHA_EXTRA, ALPHA_SALE_SIX, BETA_BUY]);
    let id = batch_id(&append(&state, &first).await);
    let alpha = instrument_id(&state, ALPHA).await;
    manual_trade(&state, alpha, "Buy", "2026-01-10", 2).await;
    let before = ledger(&state).await;
    let refresh = avanza_csv(&[ALPHA_TEN, ALPHA_SALE_SIX_MOVED, BETA_BUY]);
    let shown = preview(&state, &refresh, "").await;

    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let after = ledger(&state).await;
    let removed = before
        .iter()
        .filter(|old| !after.iter().any(|kept| kept["id"] == old["id"]))
        .count();
    let ordinary = shown["refresh"]["removal_count"]
        .as_u64()
        .expect("removal count");
    let redated = shown["refresh"]["redated"]
        .as_array()
        .expect("re-dated trades")
        .len();
    assert_eq!(ordinary, 1);
    assert_eq!(redated, 1);
    assert_eq!(ordinary as usize + redated, removed);
    assert_eq!(body["removed"], removed);
    assert_eq!(body["redated"], redated);
}

#[tokio::test]
async fn preview_names_a_redated_trade_with_both_dates() {
    let state = test_state().await;
    append(&state, &avanza_csv(&[ALPHA_TEN, ALPHA_SALE_SIX])).await;
    let refresh = avanza_csv(&[ALPHA_TEN, ALPHA_SALE_SIX_MOVED]);
    let shown = preview(&state, &refresh, "").await;
    let warning = shown["warnings"]
        .as_array()
        .expect("warnings")
        .iter()
        .find(|row| row["code"] == "redated_by_avanza")
        .expect("re-dated trade warning");
    let message = warning["message"].as_str().expect("warning message");
    assert!(message.contains("2026-01-21") && message.contains("2026-01-24"));
    let trade = &shown["refresh"]["redated"][0];
    assert_eq!(trade["old_date"], "2026-01-21");
    assert_eq!(trade["new_date"], "2026-01-24");
    assert_eq!(shown["refresh"]["requires_removal_tick"], false);
    assert!(!token(&shown).is_empty());
}

#[tokio::test]
async fn preview_shows_covered_period_and_account() {
    let state = test_state().await;
    append(&state, &avanza_csv(&[ALPHA_BUY])).await;
    let skipped = "2025-12-17;ISK;Insättning;Synth transfer;0;;75;SEK;;;SEK;;";
    let refresh = avanza_csv(&[ALPHA_BUY, skipped, FUND_SKIPPED]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(
        shown["covered_period"],
        json!({ "from": "2025-12-17", "to": "2026-01-30" })
    );
    assert_eq!(shown["accounts"], json!(["ISK"]));
    assert_eq!(shown["excluded"], json!([FUND]));
    assert_eq!(shown["refresh"]["refusal"], Value::Null);
}

#[tokio::test]
async fn refresh_with_missing_blank_or_multiple_accounts_is_refused() {
    let state = test_state().await;
    let first = avanza_csv(&[ALPHA_BUY, BETA_BUY]);
    let id = batch_id(&append(&state, &first).await);
    let before = transaction_snapshot(&state, id).await;
    let missing = first.replace(";Konto;", ";").replace(";ISK;", ";");
    let blank = first.replacen(";ISK;", ";;", 1);
    let multiple = first.replacen(";ISK;", ";Test Savings;", 1);
    for (case, refresh) in [
        ("missing", missing),
        ("blank", blank),
        ("multiple", multiple),
    ] {
        let shown = preview(&state, &refresh, "").await;
        assert_eq!(
            shown["refresh"]["refusal"]["code"], "refresh_account_unclear",
            "{case}"
        );
        assert_eq!(shown["refresh"]["change_token"], Value::Null, "{case}");
        let (status, body) = send_refresh(&state, id, &refresh, &[]).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{case}: {body}");
        assert_eq!(body["error"]["code"], "refresh_account_unclear", "{case}");
        assert_eq!(transaction_snapshot(&state, id).await, before, "{case}");
    }
}

#[tokio::test]
async fn refresh_from_an_export_without_trades_is_refused() {
    let state = test_state().await;
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_BUY])).await);
    let before = transaction_snapshot(&state, id).await;
    let refresh =
        avanza_csv(&["2026-01-20;ISK;Utdelning;Synth Alpha;5;2;10;USD;;10;USD;US0000000001;"]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["refresh"]["refusal"]["code"], "refresh_no_trades");
    let (status, body) = send_refresh(&state, id, &refresh, &[]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "refresh_no_trades");
    assert_eq!(transaction_snapshot(&state, id).await, before);
}

#[tokio::test]
async fn refresh_result_offers_no_rollback_but_append_does() {
    let state = test_state().await;
    let first = avanza_csv(&[ALPHA_BUY]);
    let append_result = append(&state, &first).await;
    assert_eq!(append_result["rollback_available"], true);
    let id = batch_id(&append_result);
    let (status, body) = send_refresh(&state, id, &first, &[]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["rollback_available"], false);
    let (status, body) = send_bytes(
        &state,
        "/api/import/avanza/commit?mode=append",
        avanza_csv(&[BETA_BUY]).as_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["rollback_available"], true);
    assert_ne!(body["batch_id"], id);
    let (status, body) = send_bytes(&state, "/api/import/sharesight/commit", SYNTHETIC).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["rollback_available"], true);
}

#[tokio::test]
async fn refresh_warning_count_includes_unknown_exclusions() {
    let state = test_state().await;
    let csv = avanza_csv(&[ALPHA_BUY]);
    let id = batch_id(&append(&state, &csv).await);

    let (status, result) = send_refresh(&state, id, &csv, &[("exclude", BETA)]).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let warnings = result["warnings"].as_array().expect("warnings");
    assert!(warnings
        .iter()
        .any(|warning| warning["code"] == "unknown_exclude_key"));
    assert_eq!(result["counts"]["warnings"], warnings.len());
}

#[tokio::test]
async fn redated_partial_sale_raises_no_closing_prompt() {
    let state = test_state().await;
    let first = avanza_csv(&[ALPHA_TEN, ALPHA_SALE_SIX]);
    let id = batch_id(&append(&state, &first).await);
    let alpha = instrument_id(&state, ALPHA).await;
    set_high_conviction(&state, alpha).await;
    let refresh = avanza_csv(&[ALPHA_TEN, ALPHA_SALE_SIX_MOVED]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(shown["conviction_close_positions"], json!([]));
    assert_eq!(
        shown["refresh"]["redated"]
            .as_array()
            .expect("moved sales")
            .len(),
        1
    );
    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = ledger(&state).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(transaction_on(&rows, alpha, "2026-01-24")["type"], "Sell");
    let (_, holdings) = send_json(&state, "GET", "/api/holdings").await;
    assert_eq!(holdings["holdings"][0]["quantity"], 4);
}

#[tokio::test]
async fn convicted_full_sale_prompts_once_and_not_again_when_redated() {
    let state = test_state().await;
    let id = batch_id(&append(&state, &avanza_csv(&[ALPHA_TEN])).await);
    let alpha = instrument_id(&state, ALPHA).await;
    set_high_conviction(&state, alpha).await;
    let sale = "2026-01-21;ISK;Sälj;Synth Alpha;-10;20;200;USD;0;10;USD;US0000000001;";
    let closing = avanza_csv(&[ALPHA_TEN, sale]);
    let shown = preview(&state, &closing, "").await;
    let prompts = shown["conviction_close_positions"]
        .as_array()
        .expect("closing prompts");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["asset_key"], ALPHA);
    let (status, body) = send_refresh(&state, id, &closing, &[]).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "conviction_choice_required");
    let (status, body) = send_refresh(&state, id, &closing, &[("conviction_keep", ALPHA)]).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let moved_sale = sale.replace("2026-01-21", "2026-01-24");
    let refreshed = avanza_csv(&[ALPHA_TEN, &moved_sale]);
    let shown = preview(&state, &refreshed, "").await;
    assert_eq!(shown["conviction_close_positions"], json!([]));
    assert_eq!(
        shown["refresh"]["redated"]
            .as_array()
            .expect("moved sales")
            .len(),
        1
    );
    let (status, body) = commit_from_preview(&state, id, &refreshed, &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = ledger(&state).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(transaction_on(&rows, alpha, "2026-01-24")["type"], "Sell");
}

#[tokio::test]
async fn unsettled_row_gains_settled_fx_on_refresh() {
    let state = test_state().await;
    let first = avanza_csv(&[ALPHA_UNSETTLED, BETA_BUY]);
    let id = batch_id(&append(&state, &first).await);
    let alpha = instrument_id(&state, ALPHA).await;
    let beta = instrument_id(&state, BETA).await;
    let rows = ledger(&state).await;
    let pending = transaction_on(&rows, alpha, "2026-01-01");
    assert_eq!(pending["fx_rate_to_base"], Value::Null);
    update_transaction(&state, pending, json!({ "note": "Synthetic note" })).await;
    let beta_with_different_fx =
        "2026-02-01;ISK;Köp;Synth Beta;4;20;-880;SEK;0;11;USD;US0000000002;";
    let refresh = avanza_csv(&[ALPHA_SETTLED, beta_with_different_fx]);
    let shown = preview(&state, &refresh, "").await;
    assert_eq!(
        shown["refresh"]["fills"]
            .as_array()
            .expect("settlement fills")
            .len(),
        1
    );
    assert_eq!(shown["refresh"]["fills"][0]["asset_key"], ALPHA);
    assert_eq!(shown["refresh"]["requires_removal_tick"], false);
    let (status, body) = commit_from_preview(&state, id, &refresh, &shown).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["filled"], 1);
    let after = ledger(&state).await;
    let settled = transaction_on(&after, alpha, "2026-01-01");
    assert_eq!(settled["id"], pending["id"]);
    assert_eq!(settled["fx_rate_to_base"], "10");
    assert_eq!(settled["note"], "Synthetic note");
    assert_eq!(settled["source_value"], "500");
    assert_eq!(settled["source_currency"], "USD");
    assert_eq!(settled["brokerage"], "2");
    assert_eq!(
        transaction_on(&after, beta, "2026-02-01"),
        transaction_on(&rows, beta, "2026-02-01"),
    );
}
