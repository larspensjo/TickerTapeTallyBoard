use rust_decimal::Decimal;
use serde_json::json;

use super::{avanza_csv, send_bytes, send_json, test_state, AppState, StatusCode, Value};

const PREVIEW: &str = "/api/import/avanza/preview";
const APPEND_PREVIEW: &str = "/api/import/avanza/preview?mode=append";
const COMMIT: &str = "/api/import/avanza/commit";
const AMOUNT_MISMATCH: &str = "dividend_amount_mismatch";
const COUNT_UNVERIFIED: &str = "dividend_share_count_unverified";
const COUNT_FROM_FILE: &str = "dividend_share_count_from_file";
const RESTATED_LABEL: &str = "dividend re-stated by Avanza";
const COUNT_FROM_FILE_LABEL: &str = "a replacement's share count was counted from this file only";
const FILE_ONLY: &str = "counted from this file only";

const SEK_BUY_TEN: &str =
    "2026-01-01;ISK;Köp;Synthetic Dividend Stock;10;10;-100;SEK;0;;SEK;SE0000000001;";
const SEK_BUY_TWELVE: &str =
    "2026-01-01;ISK;Köp;Synthetic Dividend Stock;12;10;-120;SEK;0;;SEK;SE0000000001;";
const SEK_BUY_TWO: &str =
    "2026-01-04;ISK;Köp;Synthetic Dividend Stock;2;10;-20;SEK;0;;SEK;SE0000000001;";
const USD_BUY_TWO: &str =
    "2026-01-04;ISK;Köp;Synthetic Dollar Stock;2;10;-200;SEK;0;10;USD;US0000000001;";
const USD_BUY_TWELVE: &str =
    "2026-01-01;ISK;Köp;Synthetic Dollar Stock;12;10;-1200;SEK;0;10;USD;US0000000001;";
const PARTIAL_DIVIDEND: &str =
    "2026-01-10;ISK;Utdelning;Synthetic Dividend Stock;0;1;12;SEK;;;SEK;SE0000000001;";
const STORED_DIVIDEND: &str =
    "2026-01-10;ISK;Utdelning;Synthetic Dividend Stock;12;1;12;SEK;;;SEK;SE0000000001;";
const RESTATED_DIVIDEND: &str =
    "2026-01-10;ISK;Utdelning;Synthetic Dividend Stock;0;6;12;SEK;;;SEK;SE0000000001;";

async fn preview(state: &AppState, uri: &str, csv: &str) -> Value {
    let (status, body) = send_bytes(state, uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "preview: {body}");
    assert_eq!(body["errors"], json!([]), "preview: {body}");
    body
}

async fn commit(state: &AppState, uri: &str, csv: &str) -> Value {
    let (status, body) = send_bytes(state, uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::OK, "commit: {body}");
    body
}

async fn first_import(state: &AppState, rows: &[&str]) -> i64 {
    commit(state, COMMIT, &avanza_csv(rows)).await["batch_id"]
        .as_i64()
        .expect("first import batch id")
}

fn refresh_commit_uri(batch_id: i64) -> String {
    format!("{COMMIT}?mode=replace&replace_batch_id={batch_id}")
}

fn change_token(shown: &Value) -> &str {
    shown["refresh"]["change_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .expect("refresh change token")
}

fn items<'a>(body: &'a Value, field: &str) -> &'a [Value] {
    body[field]
        .as_array()
        .unwrap_or_else(|| panic!("expected {field} array: {body}"))
}

fn warning<'a>(shown: &'a Value, code: &str) -> Option<&'a Value> {
    items(shown, "warnings")
        .iter()
        .find(|note| note["code"] == code)
}

fn warning_message<'a>(shown: &'a Value, code: &str, row: Option<usize>) -> &'a str {
    let note = warning(shown, code).unwrap_or_else(|| panic!("missing {code}: {shown}"));
    if let Some(row) = row {
        assert_eq!(note["row"], row, "{note}");
    }
    note["message"].as_str().expect("warning message")
}

fn assert_no_dividend_warnings(shown: &Value) {
    for code in [AMOUNT_MISMATCH, COUNT_UNVERIFIED, COUNT_FROM_FILE] {
        assert!(warning(shown, code).is_none(), "unexpected {code}: {shown}");
    }
}

fn assert_phrases(message: &str, phrases: &[&str]) {
    for phrase in phrases {
        assert!(message.contains(phrase), "missing {phrase:?}: {message}");
    }
}

fn assert_amount_mismatch<'a>(
    shown: &'a Value,
    row: usize,
    expected: i64,
    paid: i64,
    currency: &str,
) -> &'a str {
    let message = warning_message(shown, AMOUNT_MISMATCH, Some(row));
    let words: Vec<_> = message
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .filter(|word| !word.is_empty())
        .collect();
    for amount in [expected, paid] {
        assert!(
            words.windows(2).any(|pair| {
                pair[1].trim_end_matches('.') == currency
                    && pair[0].parse::<Decimal>() == Ok(Decimal::from(amount))
            }),
            "missing {amount} {currency}: {message}"
        );
    }
    message
}

fn restated_removal(shown: &Value) -> &Value {
    let refresh = &shown["refresh"];
    assert_eq!(refresh["requires_removal_tick"], true, "{shown}");
    assert_eq!(refresh["removal_count"], 1, "{shown}");
    let removals = items(refresh, "removals");
    assert_eq!(removals.len(), 1, "{shown}");
    let removal = &removals[0];
    assert_eq!(removal["kind"], "DIVIDEND", "{removal}");
    assert_eq!(removal["quantity"], 12, "{removal}");
    assert_eq!(removal["trade_date"], "2026-01-10", "{removal}");
    assert!(
        items(removal, "labels").contains(&json!(RESTATED_LABEL)),
        "{removal}"
    );
    removal
}

fn assert_candidate(message: &str, row: usize, shares: usize) {
    assert!(
        message.split("export row ").skip(1).any(|candidate| {
            let Some((number, details)) = candidate.split_once(|c: char| !c.is_ascii_digit())
            else {
                return false;
            };
            let words: Vec<_> = details.split_whitespace().collect();
            number.parse::<usize>() == Ok(row)
                && words.windows(2).any(|pair| {
                    pair[0].parse::<usize>() == Ok(shares)
                        && pair[1].trim_end_matches(|c: char| c.is_ascii_punctuation()) == "shares"
                })
        }),
        "missing export row {row} with {shares} shares: {message}"
    );
}

#[tokio::test]
#[ignore = "red: No warning."]
async fn partial_export_dividend_with_counted_shares_is_warned_in_refresh() {
    let state = test_state().await;
    let batch_id = first_import(&state, &[SEK_BUY_TEN]).await;
    let csv = avanza_csv(&[SEK_BUY_TWO, PARTIAL_DIVIDEND]);
    let shown = preview(&state, PREVIEW, &csv).await;
    assert_eq!(shown["replace_candidate_batch_id"], batch_id, "{shown}");
    assert_eq!(shown["refresh"]["kept_out_of_period"], 1, "{shown}");
    assert_eq!(shown["refresh"]["requires_removal_tick"], false, "{shown}");
    let result = commit(&state, &refresh_commit_uri(batch_id), &csv).await;
    assert_eq!(result["counts"]["dividends"], 1, "{result}");

    assert_phrases(
        assert_amount_mismatch(&shown, 3, 2, 12, "SEK"),
        &[FILE_ONLY],
    );
}

#[tokio::test]
#[ignore = "red: No warning."]
async fn partial_export_dividend_is_warned_in_append() {
    let state = test_state().await;
    let batch_id = first_import(&state, &[SEK_BUY_TEN]).await;
    let csv = avanza_csv(&[SEK_BUY_TWO, PARTIAL_DIVIDEND]);
    let shown = preview(&state, APPEND_PREVIEW, &csv).await;
    assert!(shown["refresh"].is_null(), "{shown}");
    let result = commit(&state, COMMIT, &csv).await;
    let appended_batch_id = result["batch_id"].as_i64().expect("appended batch id");
    assert_ne!(appended_batch_id, batch_id);
    assert_eq!(result["counts"]["dividends"], 1, "{result}");

    assert_phrases(
        assert_amount_mismatch(&shown, 3, 2, 12, "SEK"),
        &[FILE_ONLY],
    );
}

// Guard: a USD dividend that reconciles after conversion imports without a dividend warning.
#[tokio::test]
async fn foreign_dividend_that_adds_up_is_not_warned() {
    let state = test_state().await;
    let dividend =
        "2026-01-10;ISK;Utdelning;Synthetic Dollar Stock;12;0,10;12;SEK;;10;USD;US0000000001;";
    let csv = avanza_csv(&[USD_BUY_TWELVE, dividend]);
    let shown = preview(&state, APPEND_PREVIEW, &csv).await;
    assert_eq!(shown["counts"]["dividends"], 1, "{shown}");
    assert!(shown["refresh"].is_null(), "{shown}");
    let result = commit(&state, COMMIT, &csv).await;
    assert_eq!(result["counts"]["dividends"], 1, "{result}");
    assert_no_dividend_warnings(&shown);
}

#[tokio::test]
#[ignore = "red: No note."]
async fn dividend_with_rate_derived_from_cash_is_noted_not_checked() {
    let state = test_state().await;
    let dividend = "2026-01-10;ISK;Utdelning;Synthetic Dollar Stock;0;1;12;SEK;;;USD;US0000000001;";
    let csv = avanza_csv(&[USD_BUY_TWO, dividend]);
    let shown = preview(&state, APPEND_PREVIEW, &csv).await;
    let result = commit(&state, COMMIT, &csv).await;
    assert_eq!(result["counts"]["dividends"], 1, "{result}");
    assert!(warning(&shown, AMOUNT_MISMATCH).is_none(), "{shown}");
    assert_phrases(
        warning_message(&shown, COUNT_UNVERIFIED, Some(3)),
        &[FILE_ONLY],
    );
}

#[tokio::test]
#[ignore = "red: No warning."]
async fn dividend_without_a_rate_is_checked_in_its_own_currency() {
    let state = test_state().await;
    let dividend = "2026-01-10;ISK;Utdelning;Synthetic Dollar Stock;0;1;12;USD;;;USD;US0000000001;";
    let csv = avanza_csv(&[USD_BUY_TWO, dividend]);
    let shown = preview(&state, APPEND_PREVIEW, &csv).await;
    let result = commit(&state, COMMIT, &csv).await;
    assert_eq!(result["counts"]["dividends"], 1, "{result}");

    assert_phrases(
        assert_amount_mismatch(&shown, 3, 2, 12, "USD"),
        &[FILE_ONLY],
    );
}

#[tokio::test]
#[ignore = "red: No warning; fills are not checked."]
async fn settlement_fill_of_a_dividend_is_checked() {
    let state = test_state().await;
    let unsettled =
        "2026-01-10;ISK;Utdelning;Synthetic Dollar Stock;12;1;12;USD;;;USD;US0000000001;";
    let batch_id = first_import(&state, &[USD_BUY_TWELVE, unsettled]).await;
    let settled =
        "2026-01-10;ISK;Utdelning;Synthetic Dollar Stock;12;1;100;SEK;;10;USD;US0000000001;";
    let csv = avanza_csv(&[USD_BUY_TWELVE, settled]);
    let shown = preview(&state, PREVIEW, &csv).await;
    let fills = items(&shown["refresh"], "fills");
    assert_eq!(fills.len(), 1, "{shown}");
    assert_eq!(fills[0]["kind"], "DIVIDEND", "{shown}");
    assert_eq!(fills[0]["fx_rate_to_base"], "10", "{shown}");
    assert_eq!(shown["refresh"]["removal_count"], 0, "{shown}");
    assert_eq!(shown["refresh"]["requires_removal_tick"], false, "{shown}");
    let uri = format!(
        "{}&confirm_changes={}",
        refresh_commit_uri(batch_id),
        change_token(&shown)
    );
    let result = commit(&state, &uri, &csv).await;
    assert_eq!(result["filled"], 1, "{result}");
    assert_eq!(result["counts"]["dividends"], 0, "{result}");

    assert_amount_mismatch(&shown, 3, 120, 100, "SEK");
}

#[tokio::test]
#[ignore = "red: Restated label only."]
async fn restated_dividend_with_counted_shares_is_flagged() {
    let state = test_state().await;
    let batch_id = first_import(&state, &[SEK_BUY_TWELVE, STORED_DIVIDEND]).await;
    let csv = avanza_csv(&[SEK_BUY_TWO, RESTATED_DIVIDEND]);
    let shown = preview(&state, PREVIEW, &csv).await;
    let removal = restated_removal(&shown);

    let uri = refresh_commit_uri(batch_id);
    let (status, body) = send_bytes(&state, &uri, csv.as_bytes()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "refresh_changes_unconfirmed");
    let confirmed_uri = format!("{uri}&confirm_changes={}", change_token(&shown));
    let result = commit(&state, &confirmed_uri, &csv).await;
    assert_eq!(result["counts"]["dividends"], 1, "{result}");

    assert!(
        items(removal, "labels").contains(&json!(COUNT_FROM_FILE_LABEL)),
        "missing {COUNT_FROM_FILE_LABEL:?}: {removal}"
    );
    let message = warning_message(&shown, COUNT_FROM_FILE, None);
    assert_phrases(
        message,
        &[
            "Synthetic Dividend Stock",
            "2026-01-10",
            "12 shares",
            FILE_ONLY,
        ],
    );
    assert_candidate(message, 3, 2);
}

// Guard: a computed count equal to the stored count leaves only the restatement label.
#[tokio::test]
async fn restated_dividend_with_an_equal_computed_count_is_not_flagged() {
    let state = test_state().await;
    first_import(&state, &[SEK_BUY_TWELVE, STORED_DIVIDEND]).await;
    let dividend =
        "2026-01-10;ISK;Utdelning;Synthetic Dividend Stock;0;1,02;12;SEK;;;SEK;SE0000000001;";
    let csv = avanza_csv(&[SEK_BUY_TWELVE, dividend]);
    let shown = preview(&state, PREVIEW, &csv).await;
    assert_eq!(restated_removal(&shown)["labels"], json!([RESTATED_LABEL]));
    assert_no_dividend_warnings(&shown);
}

#[tokio::test]
#[ignore = "red: No warning."]
async fn several_restatement_candidates_are_all_named() {
    let state = test_state().await;
    let batch_id = first_import(&state, &[SEK_BUY_TWELVE, STORED_DIVIDEND]).await;
    let extra_buy = "2026-01-11;ISK;Köp;Synthetic Dividend Stock;1;10;-10;SEK;0;;SEK;SE0000000001;";
    let second_dividend =
        "2026-01-13;ISK;Utdelning;Synthetic Dividend Stock;0;4;12;SEK;;;SEK;SE0000000001;";
    let csv = avanza_csv(&[SEK_BUY_TWO, RESTATED_DIVIDEND, extra_buy, second_dividend]);
    let shown = preview(&state, PREVIEW, &csv).await;
    restated_removal(&shown);
    assert_eq!(shown["refresh"]["redated"], json!([]), "{shown}");
    assert_eq!(shown["assets"][0]["dividends"], 2, "{shown}");
    assert_eq!(
        shown["assets"][0]["already_imported_dividends"], 0,
        "{shown}"
    );

    let uri = format!(
        "{}&confirm_changes={}",
        refresh_commit_uri(batch_id),
        change_token(&shown)
    );
    let result = commit(&state, &uri, &csv).await;
    assert_eq!(result["counts"]["dividends"], 2, "{result}");
    let (status, body) = send_json(&state, "GET", "/api/transactions").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let dividends: Vec<_> = body
        .as_array()
        .expect("transactions")
        .iter()
        .filter(|row| row["type"] == "Dividend")
        .collect();
    assert_eq!(dividends.len(), 2, "{body}");
    for (date, quantity) in [("2026-01-10", 2), ("2026-01-13", 3)] {
        assert!(
            dividends
                .iter()
                .any(|row| row["trade_date"] == date && row["quantity"] == quantity),
            "missing dividend of {quantity} shares on {date}: {body}"
        );
    }

    let message = warning_message(&shown, COUNT_FROM_FILE, None);
    assert_phrases(
        message,
        &[
            "Synthetic Dividend Stock",
            "2026-01-10",
            "12 shares",
            FILE_ONLY,
        ],
    );
    assert_candidate(message, 3, 2);
    assert_candidate(message, 5, 3);
}

// Guard: a differing count supplied by Avanza leaves only the restatement label.
#[tokio::test]
async fn restated_dividend_with_a_given_share_count_is_not_flagged() {
    let state = test_state().await;
    first_import(&state, &[SEK_BUY_TWELVE, STORED_DIVIDEND]).await;
    let dividend =
        "2026-01-10;ISK;Utdelning;Synthetic Dividend Stock;2;6;12;SEK;;;SEK;SE0000000001;";
    let csv = avanza_csv(&[SEK_BUY_TWO, dividend]);
    let shown = preview(&state, PREVIEW, &csv).await;
    assert_eq!(restated_removal(&shown)["labels"], json!([RESTATED_LABEL]));
    assert_no_dividend_warnings(&shown);
}
