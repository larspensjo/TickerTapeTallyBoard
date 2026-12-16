use axum::http::{Method, StatusCode};
use serde_json::Value;

use super::{
    create_instrument, send,
    shared_ledger::{HeldWrite, JournalMode, LockKind, SharedLedgerFile},
    BUY_1_DATE,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn instrument_delete_waits_for_another_connections_write() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("instrument-delete-after-buy", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;
        let instrument_id = create_instrument(&state).await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        sqlx::query(
            "INSERT INTO transactions (instrument_id, type, trade_date, quantity, price, currency)
             VALUES (?, 'BUY', ?, 5, '12', 'SEK')",
        )
        .bind(instrument_id)
        .bind(BUY_1_DATE)
        .execute(competing.conn())
        .await
        .expect("stage the other connection's manual buy");
        let request_state = state.clone();
        let (status, body) = competing
            .release_when_waiting_or_answered(&signal, async move {
                send(
                    &request_state,
                    Method::DELETE,
                    &format!("/api/instruments/{instrument_id}"),
                    Value::Null,
                )
                .await
            })
            .await;

        let (listed, instruments) =
            send(&state, Method::GET, "/api/instruments", Value::Null).await;
        let still_listed = listed == StatusCode::OK
            && instruments
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["id"] == instrument_id));
        file.close().await;
        outcomes.push((status, body, still_listed));
    }

    for (status, body, still_listed) in outcomes {
        assert_eq!(
            (status, body["error"]["code"].as_str(), still_listed),
            (StatusCode::CONFLICT, Some("instrument_not_deletable"), true),
            "the instrument delete is refused because the instrument now has transactions"
        );
    }
}
