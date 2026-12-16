use super::{
    avanza_csv, db, send_bytes, send_json, send_json_body,
    shared_ledger::{HeldWrite, JournalMode, LockKind, SharedLedgerFile},
    AppState, StatusCode, Value, SHARESIGHT_INDEX_BUY, STOCK_BUY, STOCK_EXTRA, STOCK_ISIN as STOCK,
};
use chrono::{Days, NaiveDate};
use serde_json::json;
use ticker_tape_tally_board_backend::{clock::Clock, data_revision};

const FUND: &str = "SE0000000002";
const ETF: &str = "IE0000000003";
const LOCKED_FUND: &str = "LU0000000004";
const FUND_NAME: &str = "Synthetic Index Fund";
const LOCKED_FUND_NAME: &str = "Synthetic Fractional Fund";
const IGNORED_ON: &str = "2026-01-10";

const FUND_BUY: &str = "2026-01-05;ISK;Köp;Synthetic Index Fund;5;10;;EUR;;;EUR;SE0000000002;";
const FUND_LATER: &str = "2026-01-31;ISK;Köp;Synthetic Index Fund;2;11;;EUR;;;EUR;SE0000000002;";
const ETF_BUY: &str = "2026-01-12;ISK;Köp;Synthetic ETF;3;20;-600;SEK;0;10;USD;IE0000000003;";
const LOCKED_BUY: &str =
    "2026-01-25;ISK;Köp;Synthetic Fractional Fund;1,5;12;-180;SEK;0;10;USD;LU0000000004;";

fn ignored_day() -> NaiveDate {
    NaiveDate::parse_from_str(IGNORED_ON, "%Y-%m-%d").expect("ignored day")
}

async fn state() -> AppState {
    AppState::for_tests()
        .await
        .with_clock(Clock::fixed(ignored_day()))
}

fn items<'a>(body: &'a Value, field: &str) -> &'a [Value] {
    body[field]
        .as_array()
        .unwrap_or_else(|| panic!("expected an array in {field}: {body}"))
}

fn asset<'a>(preview: &'a Value, isin: &str) -> &'a Value {
    items(preview, "assets")
        .iter()
        .find(|asset| asset["asset_key"] == isin)
        .unwrap_or_else(|| panic!("missing asset {isin}: {preview}"))
}

fn ignored<'a>(preview: &'a Value, isin: &str) -> &'a Value {
    items(preview, "ignored")
        .iter()
        .find(|entry| entry["isin"] == isin)
        .unwrap_or_else(|| panic!("missing ignored security {isin}: {preview}"))
}

fn excluded_keys(keys: &Value) -> String {
    keys.as_array()
        .expect("excluded asset keys")
        .iter()
        .map(|key| key.as_str().expect("asset key"))
        .collect::<Vec<_>>()
        .join(",")
}

async fn put_ignore(state: &AppState, isin: &str, name: &str) -> (StatusCode, Value) {
    send_json_body(
        state,
        "PUT",
        &format!("/api/import/avanza/ignore-list/{isin}"),
        json!({ "name": name }),
    )
    .await
}

async fn ignore(state: &AppState, isin: &str, name: &str) -> Value {
    let (status, body) = put_ignore(state, isin, name).await;
    assert_eq!(status, StatusCode::OK, "ignoring {isin}: {body}");
    body
}

async fn remove_ignore(state: &AppState, isin: &str, removed: bool) {
    let (status, body) = send_json(
        state,
        "DELETE",
        &format!("/api/import/avanza/ignore-list/{isin}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "un-ignoring {isin}: {body}");
    assert_eq!(body["removed"], removed);
}

async fn preview(state: &AppState, csv: &str, query: &str) -> Value {
    let (status, body) = send_bytes(
        state,
        &format!("/api/import/avanza/preview{query}"),
        csv.as_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "Avanza preview: {body}");
    body
}

async fn append(state: &AppState, csv: &str, exclude: Option<&str>) -> (StatusCode, Value) {
    let mut uri = "/api/import/avanza/commit?mode=append".to_owned();
    if let Some(keys) = exclude {
        uri.push_str("&exclude=");
        uri.push_str(keys);
    }
    send_bytes(state, &uri, csv.as_bytes()).await
}

async fn import_stock(state: &AppState, rows: &[&str]) {
    let (status, body) = append(state, &avanza_csv(rows), None).await;
    assert_eq!(status, StatusCode::OK, "seeding stock transactions: {body}");
}

async fn refresh(state: &AppState, csv: &str, shown: &Value, exclude: &str) -> Value {
    assert_eq!(shown["mode"], "refresh");
    assert_eq!(shown["refresh"]["requires_removal_tick"], true);
    let candidate = shown["replace_candidate_batch_id"]
        .as_i64()
        .expect("refresh candidate batch ID");
    let token = shown["refresh"]["change_token"]
        .as_str()
        .expect("change token");
    let uri = format!(
        "/api/import/avanza/commit?mode=replace&replace_batch_id={candidate}&exclude={exclude}&confirm_changes={token}"
    );
    let (status, body) = send_bytes(state, &uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "refresh with preview token: {body}");
    body
}

async fn first_refresh_fixture(state: &AppState, include_locked_fund: bool) -> String {
    import_stock(state, &[STOCK_BUY, STOCK_EXTRA]).await;
    ignore(state, FUND, FUND_NAME).await;
    let mut rows = vec![STOCK_BUY, FUND_BUY, FUND_LATER];
    if include_locked_fund {
        rows.push(LOCKED_BUY);
    }
    avanza_csv(&rows)
}

async fn create_instrument(state: &AppState, symbol: &str, isin: Option<&str>) -> i64 {
    let (status, body) = send_json_body(
        state,
        "POST",
        "/api/instruments",
        json!({
            "symbol": symbol,
            "exchange": "AVANZA",
            "name": "Synthetic Instrument",
            "type": "Stock",
            "currency": if symbol == FUND { "EUR" } else { "USD" },
            "isin": isin,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "creating instrument: {body}");
    body["id"].as_i64().expect("instrument ID")
}

async fn manual_buy(state: &AppState, instrument_id: i64, currency: &str) -> Value {
    let (status, body) = send_json_body(
        state,
        "POST",
        "/api/transactions",
        json!({
            "instrument_id": instrument_id,
            "type": "Buy",
            "trade_date": ignored_day().to_string(),
            "quantity": 3,
            "price": "13",
            "currency": currency,
            "fx_rate_to_base": "11",
            "note": "Synthetic manual trade",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "creating a manual buy: {body}");
    body
}

async fn transactions_for(state: &AppState, symbol: &str) -> Vec<Value> {
    let (status, instruments) = send_json(state, "GET", "/api/instruments").await;
    assert_eq!(status, StatusCode::OK, "listing instruments: {instruments}");
    let ids: Vec<_> = instruments
        .as_array()
        .expect("instruments")
        .iter()
        .filter(|instrument| {
            instrument["exchange"] == "AVANZA"
                && instrument["symbol"]
                    .as_str()
                    .is_some_and(|key| key.eq_ignore_ascii_case(symbol))
        })
        .map(|instrument| instrument["id"].as_i64().expect("instrument ID"))
        .collect();

    let (status, transactions) = send_json(state, "GET", "/api/transactions").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "listing transactions: {transactions}"
    );
    transactions
        .as_array()
        .expect("transactions")
        .iter()
        .filter(|row| ids.contains(&row["instrument_id"].as_i64().expect("instrument ID")))
        .cloned()
        .collect()
}

#[tokio::test]
async fn ignored_security_is_listed_once_and_left_out_of_the_asset_tables() {
    let state = state().await;
    ignore(&state, FUND, FUND_NAME).await;
    let csv = avanza_csv(&[STOCK_BUY, FUND_BUY]);
    let shown = preview(&state, &csv, "").await;

    for field in ["assets", "already_imported_assets"] {
        assert!(items(&shown, field)
            .iter()
            .all(|asset| asset["asset_key"] != FUND));
    }
    assert_eq!(items(&shown, "ignored").len(), 1);
    let fund = ignored(&shown, FUND);
    assert_eq!(fund["name"], FUND_NAME);
    assert_eq!(fund["ignored_on"], IGNORED_ON);
    assert_eq!(fund["asset_keys"], json!([FUND]));
    assert_eq!(asset(&shown, STOCK)["can_ignore"], true);
}

#[tokio::test]
async fn ignored_security_leaves_counts_warnings_and_new_instruments() {
    let state = state().await;
    ignore(&state, FUND, FUND_NAME).await;
    let csv = avanza_csv(&[
        FUND_BUY,
        FUND_LATER,
        "2026-01-11;ISK;Insättning;Synthetic Index Fund;0;;75;EUR;;;EUR;SE0000000002;",
        STOCK_BUY,
        "2026-01-15;ISK;Split värdepapper;Synthetic Stock;-5;;;;;;USD;US0000000001;",
        "2026-01-15;ISK;Split värdepapper;Synthetic Stock;10;;;;;;USD;US0000000001;",
    ]);
    let shown = preview(&state, &csv, "").await;

    assert_eq!(shown["counts"]["rows"], 3);
    assert_eq!(shown["counts"]["buys"], 1);
    assert_eq!(shown["counts"]["splits"], 2);
    assert_eq!(shown["counts"]["skipped"], 0);
    assert_eq!(shown["counts"]["new_instruments"], 1);
    assert!(items(&shown, "warnings").is_empty());
    let instruments = items(&shown, "new_instruments");
    assert_eq!(instruments.len(), 1);
    assert_eq!(instruments[0]["symbol"], STOCK);
}

#[tokio::test]
async fn asset_less_warning_stays_and_does_not_block() {
    let state = state().await;
    ignore(&state, FUND, FUND_NAME).await;
    let csv = avanza_csv(&[
        STOCK_BUY,
        FUND_BUY,
        "2026-01-31;ISK;Utdelning;Synthetic Cash Entry;0;;3;SEK;;;SEK;;",
    ]);
    let shown = preview(&state, &csv, "").await;
    assert!(items(&shown, "warnings")
        .iter()
        .any(|warning| warning["code"] == "missing_isin"));
    assert!(items(&shown, "errors").is_empty());

    let excluded = excluded_keys(&shown["excluded"]);
    assert_eq!(excluded, FUND);
    let (status, body) = append(&state, &csv, Some(&excluded)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn covered_period_still_includes_ignored_rows() {
    let state = state().await;
    import_stock(&state, &[STOCK_BUY]).await;
    ignore(&state, FUND, FUND_NAME).await;
    let csv = avanza_csv(&[FUND_BUY, STOCK_EXTRA]);
    let shown = preview(&state, &csv, "").await;

    assert_eq!(shown["mode"], "refresh");
    assert_eq!(
        shown["covered_period"],
        json!({ "from": "2026-01-05", "to": "2026-01-20" })
    );
}

#[tokio::test]
async fn lower_case_export_key_is_excluded_through_an_append() {
    let state = state().await;
    ignore(&state, FUND, FUND_NAME).await;
    let lower_case_buy = FUND_BUY.replace(FUND, "se0000000002");
    let csv = avanza_csv(&[STOCK_BUY, &lower_case_buy]);
    let shown = preview(&state, &csv, "").await;

    let asset_keys = &ignored(&shown, FUND)["asset_keys"];
    assert_eq!(items(&shown, "ignored").len(), 1);
    assert_eq!(asset_keys, &json!(["se0000000002"]));
    let excluded = excluded_keys(asset_keys);
    let (status, body) = append(&state, &csv, Some(&excluded)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(transactions_for(&state, STOCK).await.len(), 1);
    assert!(transactions_for(&state, FUND).await.is_empty());
}

#[tokio::test]
async fn first_preview_leaves_ignored_out_and_its_token_matches_a_commit_excluding_them() {
    let state = state().await;
    let csv = first_refresh_fixture(&state, false).await;
    let shown = preview(&state, &csv, "").await;
    assert!(items(&shown, "assets")
        .iter()
        .all(|asset| asset["asset_key"] != FUND));
    assert_eq!(shown["counts"]["rows"], 1);
    assert_eq!(shown["counts"]["buys"], 1);
    assert_eq!(shown["refresh"]["removal_count"], 1);

    let body = refresh(&state, &csv, &shown, FUND).await;
    assert_eq!(body["removed"], 1);
    assert!(transactions_for(&state, FUND).await.is_empty());
}

#[tokio::test]
async fn first_usable_preview_and_commit_agree_on_every_deselected_asset() {
    let state = state().await;
    let csv = first_refresh_fixture(&state, true).await;
    let shown = preview(&state, &csv, "").await;

    // The client seeds the selection from the echo and the mode from this response.
    // That selection is current immediately, and Avanza commit sends the echo.
    assert_eq!(shown["excluded"], json!([LOCKED_FUND, FUND]));
    assert_eq!(asset(&shown, LOCKED_FUND)["default_selected"], false);
    assert!(asset(&shown, LOCKED_FUND)["skipped_reason"].is_string());
    assert_eq!(shown["refresh"]["removal_count"], 1);
    let excluded = excluded_keys(&shown["excluded"]);
    let body = refresh(&state, &csv, &shown, &excluded).await;
    assert_eq!(body["removed"], 1);
    let stock_trades = transactions_for(&state, STOCK).await;
    assert_eq!(stock_trades.len(), 1);
    assert_eq!(stock_trades[0]["trade_date"], "2026-01-01");
    assert!(transactions_for(&state, FUND).await.is_empty());
    assert!(transactions_for(&state, LOCKED_FUND).await.is_empty());
}

#[tokio::test]
async fn unignore_restores_ordinary_eligibility() {
    let state = state().await;
    let csv = first_refresh_fixture(&state, true).await;
    ignore(&state, LOCKED_FUND, LOCKED_FUND_NAME).await;
    let shown = preview(&state, &csv, "").await;
    let fund = ignored(&shown, FUND);
    let locked = ignored(&shown, LOCKED_FUND);
    assert_eq!(fund["default_selected"], true);
    assert_eq!(locked["default_selected"], false);
    assert!(locked["skipped_reason"]
        .as_str()
        .is_some_and(|reason| !reason.trim().is_empty()));
    let keep_excluded = excluded_keys(&locked["asset_keys"]);
    assert_eq!(keep_excluded, LOCKED_FUND);

    remove_ignore(&state, FUND, true).await;
    remove_ignore(&state, LOCKED_FUND, true).await;
    remove_ignore(&state, LOCKED_FUND, false).await;

    // The writable fund is reselected, while the fractional one remains excluded.
    let query = format!("?mode=refresh&exclude={keep_excluded}");
    let restored = preview(&state, &csv, &query).await;
    assert!(items(&restored, "ignored").is_empty());
    assert_eq!(asset(&restored, FUND)["default_selected"], true);
    let restored_locked = asset(&restored, LOCKED_FUND);
    assert_eq!(restored_locked["default_selected"], false);
    assert!(restored_locked["skipped_reason"]
        .as_str()
        .is_some_and(|reason| !reason.trim().is_empty()));

    let excluded = excluded_keys(&restored["excluded"]);
    assert_eq!(excluded, LOCKED_FUND);
    let body = refresh(&state, &csv, &restored, &excluded).await;
    assert_eq!(body["removed"], 1);
    assert_eq!(transactions_for(&state, FUND).await.len(), 2);
    assert!(transactions_for(&state, LOCKED_FUND).await.is_empty());
}

#[tokio::test]
async fn append_preview_also_leaves_ignored_securities_out() {
    let state = state().await;
    import_stock(&state, &[STOCK_BUY]).await;
    ignore(&state, FUND, FUND_NAME).await;
    let csv = avanza_csv(&[STOCK_EXTRA, FUND_BUY]);
    let shown = preview(&state, &csv, "?mode=append").await;

    assert_eq!(shown["mode"], "append");
    assert_eq!(shown["excluded"], json!([FUND]));
    assert_eq!(ignored(&shown, FUND)["asset_keys"], json!([FUND]));
    let assets = items(&shown, "assets");
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0]["asset_key"], STOCK);
    assert_eq!(shown["counts"]["rows"], 1);
    assert_eq!(shown["counts"]["buys"], 1);
}

#[tokio::test]
async fn all_ignored_append_is_refused_and_writes_no_batch() {
    let state = state().await;
    let (ignore_status, entry) = put_ignore(&state, FUND, FUND_NAME).await;
    let csv = avanza_csv(&[FUND_BUY]);

    // The commit takes an explicit selection. Check its refusal first so an
    // empty batch fails this test even before the ignore-list route exists.
    let (status, body) = append(&state, &csv, Some(FUND)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "nothing_to_import");
    assert_eq!(ignore_status, StatusCode::OK, "ignoring {FUND}: {entry}");

    let shown = preview(&state, &csv, "?mode=append").await;
    assert_eq!(shown["excluded"], json!([FUND]));
    assert_eq!(shown["replace_candidate_batch_id"], Value::Null);
    assert_eq!(shown["duplicate_of_batch_id"], Value::Null);
    assert!(transactions_for(&state, FUND).await.is_empty());
}

#[tokio::test]
async fn commit_writes_exactly_the_requested_selection() {
    let csv = avanza_csv(&[STOCK_BUY, FUND_BUY]);
    for (exclude, fund_trades) in [(None, 1), (Some(FUND), 0)] {
        let state = state().await;
        ignore(&state, FUND, FUND_NAME).await;
        if exclude.is_none() {
            let shown = preview(&state, &csv, "?exclude=").await;
            assert_eq!(shown["excluded"], json!([]));
            assert_eq!(asset(&shown, FUND)["can_ignore"], true);
            assert_eq!(ignored(&shown, FUND)["asset_keys"], json!([FUND]));
        }
        let (status, body) = append(&state, &csv, exclude).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(transactions_for(&state, STOCK).await.len(), 1);
        assert_eq!(transactions_for(&state, FUND).await.len(), fund_trades);
    }
}

#[tokio::test]
async fn ignoring_a_security_with_ledger_rows_is_refused() {
    let state = state().await;
    import_stock(&state, &[STOCK_BUY]).await;
    let (status, body) = put_ignore(&state, STOCK, "Synthetic Stock").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "ignore_has_ledger_rows");

    let shown = preview(&state, &avanza_csv(&[STOCK_EXTRA]), "").await;
    assert!(items(&shown, "ignored").is_empty());
}

#[tokio::test]
async fn null_isin_instrument_with_rows_blocks_ignore_and_can_ignore() {
    let state = state().await;
    let instrument_id = create_instrument(&state, ETF, None).await;
    manual_buy(&state, instrument_id, "USD").await;
    let shown = preview(&state, &avanza_csv(&[ETF_BUY]), "").await;

    assert_eq!(asset(&shown, ETF)["can_ignore"], false);
    let (status, body) = put_ignore(&state, ETF, "Synthetic ETF").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "ignore_has_ledger_rows");
}

#[tokio::test]
async fn can_ignore_only_without_ledger_rows() {
    let state = state().await;
    import_stock(&state, &[STOCK_BUY]).await;
    create_instrument(&state, "SYNETF", Some(ETF)).await;
    let csv = avanza_csv(&[STOCK_EXTRA, FUND_BUY, ETF_BUY]);
    let shown = preview(&state, &csv, "?mode=append").await;

    assert_eq!(asset(&shown, FUND)["can_ignore"], true);
    assert_eq!(asset(&shown, ETF)["can_ignore"], true);
    assert_eq!(asset(&shown, STOCK)["can_ignore"], false);
}

#[tokio::test]
async fn rows_dated_after_the_ignored_day_are_counted() {
    let state = state().await;
    ignore(&state, FUND, FUND_NAME).await;
    let csv = avanza_csv(&[
        "2026-01-09;ISK;Köp;Synthetic Index Fund;2;10;;EUR;;;EUR;SE0000000002;",
        "2026-01-10;ISK;Köp;Synthetic Index Fund;3;10;;EUR;;;EUR;SE0000000002;",
        "2026-01-11;ISK;Insättning;Synthetic Index Fund;0;;75;EUR;;;EUR;SE0000000002;",
        "2026-01-12;ISK;Köp;Synthetic Index Fund;4;11;;EUR;;;EUR;SE0000000002;",
    ]);
    let shown = preview(&state, &csv, "").await;

    assert_eq!(ignored(&shown, FUND)["rows_after_ignored"], 2);
}

#[tokio::test]
async fn ignored_security_that_gains_ledger_rows_is_flagged_and_left_untouched() {
    let state = state().await;
    let csv = first_refresh_fixture(&state, false).await;
    let id = create_instrument(&state, FUND, Some(FUND)).await;
    let entered = manual_buy(&state, id, "EUR").await;
    let shown = preview(&state, &csv, "").await;

    assert_eq!(ignored(&shown, FUND)["has_ledger_rows"], true);
    assert_eq!(shown["excluded"], json!([FUND]));
    assert!(items(&shown, "assets")
        .iter()
        .all(|asset| asset["asset_key"] != FUND));

    let excluded = excluded_keys(&shown["excluded"]);
    let body = refresh(&state, &csv, &shown, &excluded).await;
    assert_eq!(body["removed"], 1);
    assert_eq!(transactions_for(&state, FUND).await, vec![entered]);
}

#[tokio::test]
async fn repeat_ignore_keeps_the_first_day() {
    let state = state().await;
    let first = ignore(&state, FUND, FUND_NAME).await;
    assert_eq!(first["ignored_on"], IGNORED_ON);

    let later = state
        .clone()
        .with_clock(Clock::fixed(ignored_day() + Days::new(3)));
    let renamed = "Renamed Synthetic Fund";
    let repeated = ignore(&later, FUND, renamed).await;
    assert_eq!(repeated["ignored_on"], IGNORED_ON);
    assert_eq!(repeated["name"], renamed);

    let shown = preview(&later, &avanza_csv(&[STOCK_BUY]), "").await;
    let entry = ignored(&shown, FUND);
    assert_eq!(items(&shown, "ignored").len(), 1);
    assert_eq!(entry["ignored_on"], IGNORED_ON);
    assert_eq!(entry["name"], renamed);
    assert_eq!(entry["asset_keys"], json!([]));
    assert_eq!(shown["excluded"], json!([]));
}

#[tokio::test]
async fn invalid_isin_is_rejected() {
    let state = state().await;
    let (status, body) = put_ignore(&state, "abc", FUND_NAME).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "invalid_isin");
}

#[tokio::test]
async fn blank_ignore_name_is_rejected() {
    let state = state().await;
    let (status, body) = put_ignore(&state, FUND, " \t ").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "invalid_name");
}

#[tokio::test]
async fn ignore_name_over_200_characters_is_rejected() {
    let state = state().await;
    let name = "x".repeat(201);
    let (status, body) = put_ignore(&state, FUND, &name).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "invalid_name");
}

#[tokio::test]
async fn lower_case_delete_removes_the_upper_case_ignore_entry() {
    let state = state().await;
    let entry = ignore(&state, FUND, FUND_NAME).await;
    assert_eq!(entry["isin"], FUND);

    remove_ignore(&state, "se0000000002", true).await;

    let shown = preview(&state, &avanza_csv(&[STOCK_BUY, FUND_BUY]), "").await;
    assert!(items(&shown, "ignored").is_empty());
}

#[tokio::test]
async fn ignored_securities_are_sorted_by_name() {
    let state = state().await;
    let etf_name = "Synthetic Zeta ETF";
    ignore(&state, ETF, etf_name).await;
    ignore(&state, FUND, FUND_NAME).await;

    let shown = preview(&state, &avanza_csv(&[ETF_BUY, FUND_BUY]), "").await;
    let entries = items(&shown, "ignored");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["name"], FUND_NAME);
    assert_eq!(entries[1]["name"], etf_name);
}

#[tokio::test]
async fn sharesight_preview_ignores_the_list() {
    let state = state().await;
    let (ignore_status, entry) = put_ignore(&state, FUND, FUND_NAME).await;
    let (status, shown) = send_bytes(
        &state,
        "/api/import/sharesight/preview",
        SHARESIGHT_INDEX_BUY.as_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "Sharesight preview: {shown}");
    assert_eq!(shown["ignored"], json!([]));
    let assets = items(&shown, "assets");
    assert_eq!(assets.len(), 1);
    assert!(assets.iter().all(|asset| asset["can_ignore"] == false));
    assert_eq!(ignore_status, StatusCode::OK, "ignoring {FUND}: {entry}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn ignore_blocked_past_the_busy_timeout_is_refused_as_busy() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("ignore-list-busy", mode).await;
        let state = file
            .state_a_with_busy_timeout(100)
            .await
            .with_clock(Clock::fixed(ignored_day()));
        let pool_b = file.pool_b().await;
        let before = state
            .revision
            .current()
            .await
            .expect("read initial revision");

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        sqlx::query(
            "INSERT INTO instruments (symbol, exchange, name, type, currency)
             VALUES ('SYNTH-OTHER', 'STO', 'Synthetic Unrelated Asset', 'STOCK', 'SEK')",
        )
        .execute(competing.conn())
        .await
        .expect("stage an unrelated write");
        let (status, body) = put_ignore(&state, FUND, FUND_NAME).await;
        competing.release().await;

        let ignore_list = db::import_ignore_list::list(&pool_b)
            .await
            .expect("read the ignore list");
        let after = data_revision::current(&pool_b)
            .await
            .expect("read final revision");
        let (retry_status, _) = put_ignore(&state, FUND, FUND_NAME).await;
        file.close().await;
        outcomes.push((
            status,
            body,
            ignore_list.is_empty(),
            before == after,
            retry_status,
        ));
    }

    for (status, body, list_empty, revision_unchanged, retry_status) in outcomes {
        assert_eq!(
            (
                status,
                body["error"]["code"].as_str(),
                list_empty,
                revision_unchanged,
            ),
            (StatusCode::CONFLICT, Some("ledger_busy"), true, true),
            "an ignore that cannot get the lock is refused as busy"
        );
        assert_eq!(
            (retry_status,),
            (StatusCode::OK,),
            "the ignore succeeds once the lock is free"
        );
    }
}
