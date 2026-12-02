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
    let bytes = csv.as_bytes();
    let (status, preview) = send_bytes(state, "/api/import/avanza/preview", bytes).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "refresh preview should succeed: {preview}"
    );

    let mut uri = refresh_uri(batch_id);
    if let Some(token) = preview["refresh"]["change_token"].as_str() {
        let confirmation =
            reqwest::Url::parse_with_params("http://localhost", [("confirm_changes", token)])
                .expect("confirmation URL");
        uri.push('&');
        uri.push_str(confirmation.query().expect("confirmation query"));
    }
    send_bytes(state, &uri, bytes).await
}

async fn instrument_id(state: &AppState, isin: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM instruments WHERE isin = ?")
        .bind(isin)
        .fetch_one(&state.pool)
        .await
        .expect("instrument id")
}

#[tokio::test]
#[ignore = "fixed by the covered-period refresh rule"]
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
#[ignore = "fixed by the covered-period refresh rule"]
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
#[ignore = "fixed by the covered-period refresh rule"]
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
#[ignore = "fixed by the covered-period refresh rule"]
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
#[ignore = "fixed by the covered-period refresh rule"]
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
#[ignore = "fixed by the covered-period refresh rule"]
async fn deselected_instrument_keeps_all_its_batch_rows() {
    let state = test_state().await;
    let file = avanza_csv(&[
        "2026-01-01;ISK;Köp;Synth Alpha;5;10,00;-50,00;USD;0,00;10,00;USD;US0000000001;",
        "2026-01-02;ISK;Köp;Synth Beta;3;20,00;-60,00;USD;0,00;10,00;USD;US0000000002;",
    ]);
    let (status, imported) = send_bytes(&state, "/api/import/avanza/commit", file.as_bytes()).await;
    assert_eq!(status, StatusCode::OK);
    let batch_id = imported["batch_id"].as_i64().expect("batch id");

    let uri = format!("{}&exclude=US0000000001", refresh_uri(batch_id));
    let (status, body) = send_bytes(&state, &uri, file.as_bytes()).await;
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
    assert_eq!(alpha_rows, 1);
}

#[tokio::test]
#[ignore = "fixed by the covered-period refresh rule"]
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

    let uri = format!("{}&exclude=US0000000001", refresh_uri(batch_id));
    let (status, body) = send_bytes(&state, &uri, file.as_bytes()).await;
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
    let (status, body) = commit_refresh_with_preview_token(&state, batch_id, &refresh).await;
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
#[ignore = "fixed by the covered-period refresh rule"]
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
#[ignore = "fixed by the covered-period refresh rule"]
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
#[ignore = "fixed by the covered-period refresh rule"]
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
