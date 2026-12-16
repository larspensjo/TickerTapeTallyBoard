#[path = "ledger_writes/instrument_delete.rs"]
mod instrument_delete;
#[path = "support/lock_wait.rs"]
mod lock_wait;
#[path = "support/shared_ledger.rs"]
mod shared_ledger;
#[path = "ledger_writes/transaction_create_replace.rs"]
mod transaction_create_replace;
#[path = "ledger_writes/transaction_delete.rs"]
mod transaction_delete;

use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use ticker_tape_tally_board_backend::{api, db, state::AppState};
use tower::ServiceExt;

use shared_ledger::HeldWrite;

const BUY_1_DATE: &str = "2026-01-02";
const BUY_2_DATE: &str = "2026-01-03";
const SALE_DATE: &str = "2026-01-05";

async fn create_instrument(state: &AppState) -> i64 {
    create_instrument_with(state, "SYNTH-LEDGER-X", "Synthetic Ledger Asset").await
}

async fn create_instrument_with(state: &AppState, symbol: &str, name: &str) -> i64 {
    let (status, body) = send(
        state,
        Method::POST,
        "/api/instruments",
        json!({
            "symbol": symbol,
            "exchange": "STO",
            "name": name,
            "type": "Stock",
            "currency": "SEK"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create synthetic instrument: {body}"
    );
    body["id"].as_i64().expect("instrument id")
}

async fn create_transaction(
    state: &AppState,
    instrument_id: i64,
    kind: &str,
    date: &str,
    quantity: i64,
) -> i64 {
    let (status, body) = post_transaction(state, instrument_id, kind, date, quantity).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create synthetic transaction: {body}"
    );
    body["id"].as_i64().expect("transaction id")
}

async fn post_transaction(
    state: &AppState,
    instrument_id: i64,
    kind: &str,
    date: &str,
    quantity: i64,
) -> (StatusCode, Value) {
    send(
        state,
        Method::POST,
        "/api/transactions",
        transaction_body(instrument_id, kind, date, quantity),
    )
    .await
}

fn transaction_body(instrument_id: i64, kind: &str, date: &str, quantity: i64) -> Value {
    json!({
        "instrument_id": instrument_id,
        "type": kind,
        "trade_date": date,
        "quantity": quantity,
        "price": "12",
        "currency": "SEK"
    })
}

async fn send(state: &AppState, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("build ledger request");
    let response = api::router(state.clone())
        .oneshot(request)
        .await
        .expect("send ledger request");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read ledger response");
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("ledger response is JSON")
    };
    (status, body)
}

async fn delete(state: &AppState, id: i64) -> (StatusCode, Value) {
    send(
        state,
        Method::DELETE,
        &format!("/api/transactions/{id}"),
        Value::Null,
    )
    .await
}

async fn ledger_ids(pool: &SqlitePool, instrument_id: i64) -> Vec<i64> {
    db::transactions::ledger_for_instrument(pool, instrument_id)
        .await
        .expect("read instrument ledger")
        .into_iter()
        .map(|row| row.id)
        .collect()
}

async fn stage_delete(competing: &mut HeldWrite, id: i64) {
    db::transactions::delete_in_tx(competing.conn(), id)
        .await
        .expect("stage the other connection's delete");
}

async fn stage_sale(competing: &mut HeldWrite, instrument_id: i64, quantity: i64) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO transactions (instrument_id, type, trade_date, quantity, price, currency)
         VALUES (?, 'SELL', ?, ?, '12', 'SEK') RETURNING id",
    )
    .bind(instrument_id)
    .bind(SALE_DATE)
    .bind(-quantity)
    .fetch_one(competing.conn())
    .await
    .expect("stage the other connection's sale")
}
