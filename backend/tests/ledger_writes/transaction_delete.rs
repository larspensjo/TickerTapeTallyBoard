use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use ticker_tape_tally_board_backend::{api, data_revision, db, state::AppState};
use tower::ServiceExt;

use super::shared_ledger::{race_state, HeldWrite, JournalMode, LockKind, SharedLedgerFile};

const BUY_1_DATE: &str = "2026-01-02";
const BUY_2_DATE: &str = "2026-01-03";
const SALE_DATE: &str = "2026-01-05";
const BUSY_MESSAGE: &str =
    "Another change to the ledger is still being saved. Try again in a moment.";

struct SupportingBuys {
    instrument_id: i64,
    buy_1: i64,
    buy_2: i64,
    sale: i64,
}

async fn supporting_buys(state: &AppState) -> SupportingBuys {
    let instrument_id = create_instrument(state).await;
    let buy_1 = create_transaction(state, instrument_id, "Buy", BUY_1_DATE, 5).await;
    let buy_2 = create_transaction(state, instrument_id, "Buy", BUY_2_DATE, 5).await;
    let sale = create_transaction(state, instrument_id, "Sell", SALE_DATE, 4).await;
    SupportingBuys {
        instrument_id,
        buy_1,
        buy_2,
        sale,
    }
}

async fn create_instrument(state: &AppState) -> i64 {
    let (status, body) = send(
        state,
        Method::POST,
        "/api/instruments",
        json!({
            "symbol": "SYNTH-LEDGER-X",
            "exchange": "STO",
            "name": "Synthetic Ledger Asset",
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
    let (status, body) = send(
        state,
        Method::POST,
        "/api/transactions",
        json!({
            "instrument_id": instrument_id,
            "type": kind,
            "trade_date": date,
            "quantity": quantity,
            "price": "12",
            "currency": "SEK"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create synthetic transaction: {body}"
    );
    body["id"].as_i64().expect("transaction id")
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn delete_waits_for_another_connections_delete_and_validates_after_it() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("waiting-delete", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;
        let SupportingBuys {
            instrument_id,
            buy_1,
            buy_2,
            sale,
        } = supporting_buys(&state).await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        sqlx::query("DELETE FROM transactions WHERE id = ?")
            .bind(buy_1)
            .execute(competing.conn())
            .await
            .expect("stage the other connection's delete");
        let (status, body) = competing
            .release_when_waiting_or_answered(&signal, async move { delete(&state, buy_2).await })
            .await;
        let rows = ledger_ids(&pool_b, instrument_id).await;
        file.close().await;
        outcomes.push((status, body, rows, buy_2, sale));
    }

    for (status, body, rows, buy_2, sale) in outcomes {
        assert_eq!(
            (status, body["error"]["code"].as_str(), rows),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("sell_exceeds_position"),
                vec![buy_2, sale],
            ),
            "the waiting delete is refused after the other connection's delete"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn delete_waits_for_another_connections_sale_and_validates_after_it() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("delete-after-sale", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;
        let instrument_id = create_instrument(&state).await;
        let buy = create_transaction(&state, instrument_id, "Buy", BUY_1_DATE, 5).await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        let sale: i64 = sqlx::query_scalar(
            "INSERT INTO transactions (instrument_id, type, trade_date, quantity, price, currency)
             VALUES (?, 'SELL', ?, -4, '12', 'SEK') RETURNING id",
        )
        .bind(instrument_id)
        .bind(SALE_DATE)
        .fetch_one(competing.conn())
        .await
        .expect("stage the other connection's sale");
        let (status, body) = competing
            .release_when_waiting_or_answered(&signal, async move { delete(&state, buy).await })
            .await;
        let rows = ledger_ids(&pool_b, instrument_id).await;
        file.close().await;
        outcomes.push((status, body, rows, buy, sale));
    }

    for (status, body, rows, buy, sale) in outcomes {
        assert_eq!(
            (status, body["error"]["code"].as_str(), rows),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("sell_exceeds_position"),
                vec![buy, sale],
            ),
            "the waiting delete is refused after the other connection's sale"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn delete_blocked_past_the_busy_timeout_is_refused_as_busy() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("delete-busy-at-begin", mode).await;
        let state = file.state_a_with_busy_timeout(100).await;
        let pool_b = file.pool_b().await;
        let ledger = supporting_buys(&state).await;
        let before = state
            .revision
            .current()
            .await
            .expect("read initial revision");

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        sqlx::query(
            "INSERT INTO instruments (symbol, exchange, name, type, currency)
             VALUES ('SYNTH-LEDGER-Y', 'STO', 'Synthetic Unrelated Asset', 'STOCK', 'SEK')",
        )
        .execute(competing.conn())
        .await
        .expect("stage an unrelated write");
        let (status, body) = delete(&state, ledger.buy_1).await;
        competing.release().await;

        let after = data_revision::current(&pool_b)
            .await
            .expect("read final revision");
        let rows = ledger_ids(&pool_b, ledger.instrument_id).await;
        let buy_listed = rows.contains(&ledger.buy_1);
        let (retry_status, _) = delete(&state, ledger.buy_1).await;
        file.close().await;
        outcomes.push((status, body, buy_listed, before == after, retry_status));
    }

    for (status, body, buy_listed, revision_unchanged, retry_status) in outcomes {
        assert_eq!(
            (
                status,
                body["error"]["code"].as_str(),
                body["error"]["message"].as_str(),
                buy_listed,
                revision_unchanged,
            ),
            (
                StatusCode::CONFLICT,
                Some("ledger_busy"),
                Some(BUSY_MESSAGE),
                true,
                true,
            ),
            "a write that cannot get the lock is refused as busy"
        );
        assert!(body["error"].get("details").is_none());
        assert_eq!(
            (retry_status,),
            (StatusCode::NO_CONTENT,),
            "the same delete succeeds once the lock is free"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn delete_whose_commit_cannot_get_the_lock_is_refused_as_busy() {
    let mut file = SharedLedgerFile::new("delete-busy-at-commit", JournalMode::Delete).await;
    let state = file.state_a_with_busy_timeout(100).await;
    let pool_b = file.pool_b().await;
    let ledger = supporting_buys(&state).await;
    let before = state
        .revision
        .current()
        .await
        .expect("read initial revision");

    let competing = HeldWrite::begin(&pool_b, LockKind::Read).await;
    let (status, body) = delete(&state, ledger.buy_1).await;
    competing.release().await;

    let after = data_revision::current(&pool_b)
        .await
        .expect("read final revision");
    let rows = ledger_ids(&pool_b, ledger.instrument_id).await;
    let (retry_status, _) = delete(&state, ledger.buy_1).await;
    file.close().await;

    assert_eq!(
        (
            status,
            body["error"]["code"].as_str(),
            rows.contains(&ledger.buy_1),
            before == after,
        ),
        (StatusCode::CONFLICT, Some("ledger_busy"), true, true),
        "a write whose commit cannot get the lock is refused as busy and rolled back"
    );
    assert_eq!(
        (retry_status,),
        (StatusCode::NO_CONTENT,),
        "the same delete succeeds once the lock is free"
    );
}

#[tokio::test]
async fn delete_completes_on_a_one_connection_ledger() {
    let state = race_state().await;
    let ledger = supporting_buys(&state).await;
    let (status, _) = delete(&state, ledger.buy_1).await;

    assert_eq!(
        (status,),
        (StatusCode::NO_CONTENT,),
        "a delete completes on a one-connection ledger"
    );
}

#[tokio::test]
#[ignore = "fixed by atomic ledger writes"]
async fn overlapping_deletes_cannot_remove_both_supporting_buys() {
    let state = race_state().await;
    let ledger = supporting_buys(&state).await;
    let ((first, _), (second, _)) =
        tokio::join!(delete(&state, ledger.buy_1), delete(&state, ledger.buy_2));
    let mut statuses = [first.as_u16(), second.as_u16()];
    statuses.sort_unstable();
    let (holdings, _) = send(&state, Method::GET, "/api/holdings", Value::Null).await;

    assert_eq!(
        (statuses, holdings),
        ([204, 422], StatusCode::OK),
        "overlapping deletes cannot remove both supporting buys"
    );
}
