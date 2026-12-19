use axum::http::{Method, StatusCode};
use serde_json::{json, Value};
use ticker_tape_tally_board_backend::state::AppState;

use super::{
    create_instrument, create_instrument_with, create_transaction, delete, ledger_ids,
    post_transaction, send,
    shared_ledger::{race_state, HeldWrite, JournalMode, LockKind, SharedLedgerFile},
    stage_delete, stage_sale, transaction_body, BUY_1_DATE, BUY_2_DATE, SALE_DATE,
};

async fn create_target_instrument(state: &AppState) -> i64 {
    create_instrument_with(state, "SYNTH-LEDGER-Y", "Synthetic Target Asset").await
}

async fn post_sale(state: &AppState, instrument_id: i64) -> (StatusCode, Value) {
    post_transaction(state, instrument_id, "Sell", SALE_DATE, 4).await
}

async fn replace_buy(
    state: &AppState,
    id: i64,
    instrument_id: i64,
    date: &str,
    quantity: i64,
) -> (StatusCode, Value) {
    send(
        state,
        Method::PUT,
        &format!("/api/transactions/{id}"),
        transaction_body(instrument_id, "Buy", date, quantity),
    )
    .await
}

#[tokio::test]
#[ignore = "red: Accepted."]
async fn manual_entry_in_pence_on_a_pound_instrument_is_refused() {
    let state = race_state().await;
    let (status, instrument) = send(
        &state,
        Method::POST,
        "/api/instruments",
        json!({
            "symbol": "SYNTH-GBP",
            "exchange": "LSE",
            "name": "Synthetic Sterling Stock",
            "type": "Stock",
            "currency": "GBP"
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create GBP instrument: {instrument}"
    );
    let instrument_id = instrument["id"].as_i64().expect("instrument id");

    let mut buy = transaction_body(instrument_id, "Buy", BUY_1_DATE, 5);
    buy["currency"] = json!("GBp");
    let (status, body) = send(&state, Method::POST, "/api/transactions", buy).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "manual buy: {body}"
    );
    assert_eq!(body["error"]["code"], "currency_mismatch");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sale_waits_for_another_connections_sale_and_validates_after_it() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("sale-after-sale", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;
        let instrument_id = create_instrument(&state).await;
        let buy = create_transaction(&state, instrument_id, "Buy", BUY_1_DATE, 5).await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        let sale = stage_sale(&mut competing, instrument_id, 4).await;
        let (status, body) = competing
            .release_when_waiting_or_answered(&signal, async move {
                post_sale(&state, instrument_id).await
            })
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
            "the waiting sale is refused after the other connection's sale"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sale_waits_for_another_connections_delete_of_its_buy() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("sale-after-buy-delete", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;
        let instrument_id = create_instrument(&state).await;
        let buy = create_transaction(&state, instrument_id, "Buy", BUY_1_DATE, 5).await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        stage_delete(&mut competing, buy).await;
        let (status, body) = competing
            .release_when_waiting_or_answered(&signal, async move {
                post_sale(&state, instrument_id).await
            })
            .await;
        let rows = ledger_ids(&pool_b, instrument_id).await;
        file.close().await;
        outcomes.push((status, body, rows));
    }

    for (status, body, rows) in outcomes {
        assert_eq!(
            (status, body["error"]["code"].as_str(), rows),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("sell_exceeds_position"),
                Vec::<i64>::new(),
            ),
            "the waiting sale is refused after the other connection's delete of its buy"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn move_waits_for_another_connections_sale_on_the_source() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("move-after-source-sale", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;
        let source = create_instrument(&state).await;
        let target = create_target_instrument(&state).await;
        create_transaction(&state, source, "Buy", BUY_1_DATE, 5).await;
        let moved = create_transaction(&state, source, "Buy", BUY_2_DATE, 5).await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        stage_sale(&mut competing, source, 8).await;
        let (status, body) = competing
            .release_when_waiting_or_answered(&signal, async move {
                replace_buy(&state, moved, target, BUY_2_DATE, 5).await
            })
            .await;
        let still_on_source = ledger_ids(&pool_b, source).await.contains(&moved);
        file.close().await;
        outcomes.push((status, body, still_on_source));
    }

    for (status, body, still_on_source) in outcomes {
        assert_eq!(
            (status, body["error"]["code"].as_str(), still_on_source),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("sell_exceeds_position"),
                true,
            ),
            "the waiting move is refused after the other connection's sale on its source"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replace_of_a_row_another_connection_deleted_is_not_found() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("replace-after-row-delete", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;
        let source = create_instrument(&state).await;
        let target = create_target_instrument(&state).await;
        let buy = create_transaction(&state, source, "Buy", BUY_1_DATE, 5).await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        stage_delete(&mut competing, buy).await;
        let outcome = competing
            .release_when_waiting_or_answered(&signal, async move {
                replace_buy(&state, buy, target, BUY_1_DATE, 5).await
            })
            .await;
        file.close().await;
        outcomes.push(outcome);
    }

    for (status, body) in outcomes {
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::NOT_FOUND, Some("not_found")),
            "a replace of a row deleted meanwhile is not found"
        );
    }
}

#[tokio::test]
async fn creates_and_replaces_complete_on_a_one_connection_ledger() {
    let state = race_state().await;
    let source = create_instrument(&state).await;
    let target = create_target_instrument(&state).await;

    let (created, body) = post_transaction(&state, source, "Buy", BUY_1_DATE, 5).await;
    // Use a missing id if create fails so the status tuple reports the failure.
    let buy = body["id"].as_i64().unwrap_or(0);
    let (edited, _) = replace_buy(&state, buy, source, BUY_1_DATE, 6).await;
    let (moved, _) = replace_buy(&state, buy, target, BUY_1_DATE, 6).await;

    assert_eq!(
        (created, edited, moved),
        (StatusCode::CREATED, StatusCode::OK, StatusCode::OK),
        "creates and replaces complete on a one-connection ledger"
    );
}

#[tokio::test]
async fn overlapping_sales_cannot_both_draw_on_one_position() {
    let state = race_state().await;
    let instrument_id = create_instrument(&state).await;
    create_transaction(&state, instrument_id, "Buy", BUY_1_DATE, 5).await;

    let ((first, _), (second, _)) = tokio::join!(
        post_sale(&state, instrument_id),
        post_sale(&state, instrument_id),
    );
    let mut statuses = [first.as_u16(), second.as_u16()];
    statuses.sort_unstable();
    let (holdings, _) = send(&state, Method::GET, "/api/holdings", Value::Null).await;

    assert_eq!(
        (statuses, holdings),
        ([201, 422], StatusCode::OK),
        "overlapping sales cannot both draw on one position"
    );
}

#[tokio::test]
async fn sale_racing_deletion_of_its_supporting_buy_leaves_one_winner() {
    let state = race_state().await;
    let instrument_id = create_instrument(&state).await;
    let buy = create_transaction(&state, instrument_id, "Buy", BUY_1_DATE, 5).await;

    let ((sale, _), (deletion, _)) =
        tokio::join!(post_sale(&state, instrument_id), delete(&state, buy));
    let accepted = [sale, deletion]
        .into_iter()
        .filter(StatusCode::is_success)
        .count();
    let (holdings, _) = send(&state, Method::GET, "/api/holdings", Value::Null).await;

    assert_eq!(
        (accepted, holdings),
        (1, StatusCode::OK),
        "a sale racing deletion of its supporting buy leaves one winner"
    );
}
