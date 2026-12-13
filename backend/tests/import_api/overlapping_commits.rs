use super::{
    avanza_csv, db, json,
    lock_wait::LockWaitSignal,
    raw_file_hash, send_bytes, send_json, send_json_body,
    shared_ledger::{race_state, HeldWrite, JournalMode, LockKind, SharedLedgerFile},
    test_state, AppState, StatusCode, Value, SHARESIGHT_INDEX_BUY, STOCK_BUY, STOCK_EXTRA,
    STOCK_ISIN,
};

const AVANZA_COMMIT: &str = "/api/import/avanza/commit";
const SHARESIGHT_COMMIT: &str = "/api/import/sharesight/commit";
const STOCK_LATER: &str = "2026-01-25;ISK;Köp;Synthetic Stock;2;11;-220;SEK;0;10;USD;US0000000001;";
const OPENING_BUY: &str =
    "2026-01-02;ISK;Köp;Synthetic Stock;10;12;-1200;SEK;0;10;USD;US0000000001;";
const IMPORTED_SELL: &str =
    "2026-02-10;ISK;Sälj;Synthetic Stock;-5;15;750;SEK;0;10;USD;US0000000001;";

type Purchase<'a> = (&'a str, i64, &'a str);

const FIRST_PURCHASE: Purchase<'static> = ("2026-01-01", 5, "10");
const SHARED_PURCHASE: Purchase<'static> = ("2026-01-20", 3, "12");
const LATER_PURCHASE: Purchase<'static> = ("2026-01-25", 2, "11");

async fn stage_batch(competing: &mut HeldWrite, source: &str, csv: &str) -> i64 {
    db::import_batches::insert_in_tx(
        competing.conn(),
        source,
        "2026-02-11T00:00:00Z",
        &raw_file_hash(csv.as_bytes()),
    )
    .await
    .expect("stage the other connection's import batch")
}

async fn stage_buy(
    competing: &mut HeldWrite,
    instrument_id: i64,
    batch_id: i64,
    currency: &str,
    (date, quantity, price): Purchase<'_>,
) {
    sqlx::query(
        "INSERT INTO transactions
         (instrument_id, type, trade_date, quantity, price, currency, fx_rate_to_base, import_batch_id)
         VALUES (?, 'BUY', ?, ?, ?, ?, '10', ?)",
    )
    .bind(instrument_id)
    .bind(date)
    .bind(quantity)
    .bind(price)
    .bind(currency)
    .bind(batch_id)
    .execute(competing.conn())
    .await
    .expect("stage the other connection's imported buy");
}

async fn stage_avanza_batch(competing: &mut HeldWrite, csv: &str, buys: &[Purchase<'_>]) -> i64 {
    let batch_id = stage_batch(competing, "AVANZA", csv).await;
    let instrument_id = sqlx::query_scalar(
        "INSERT INTO instruments (symbol, exchange, name, type, currency, isin)
         VALUES (?, 'AVANZA', 'Synthetic Stock', 'STOCK', 'USD', ?) RETURNING id",
    )
    .bind(STOCK_ISIN)
    .bind(STOCK_ISIN)
    .fetch_one(competing.conn())
    .await
    .expect("stage the other connection's Avanza instrument");
    for &buy in buys {
        stage_buy(competing, instrument_id, batch_id, "USD", buy).await;
    }
    instrument_id
}

async fn stage_sharesight_batch(competing: &mut HeldWrite) {
    let batch_id = stage_batch(competing, "SHARESIGHT", SHARESIGHT_INDEX_BUY).await;
    let instrument_id = sqlx::query_scalar(
        "INSERT INTO instruments (symbol, exchange, name, type, currency)
         VALUES ('SYNIDX', 'XETR', 'Synthetic Index Fund', 'STOCK', 'EUR') RETURNING id",
    )
    .fetch_one(competing.conn())
    .await
    .expect("stage the other connection's Sharesight instrument");
    stage_buy(
        competing,
        instrument_id,
        batch_id,
        "EUR",
        ("2026-01-05", 1, "10"),
    )
    .await;
}

async fn transactions(state: &AppState) -> Vec<Value> {
    let (status, body) = send_json(state, "GET", "/api/transactions").await;
    assert_eq!(status, StatusCode::OK, "list transactions: {body}");
    body.as_array().expect("transactions array").clone()
}

async fn transactions_for(state: &AppState, instrument_id: i64) -> Vec<Value> {
    transactions(state)
        .await
        .into_iter()
        .filter(|row| row["instrument_id"] == instrument_id)
        .collect()
}

fn purchases(rows: &[Value]) -> Vec<Purchase<'_>> {
    let mut buys: Vec<_> = rows
        .iter()
        .filter(|row| row["type"] == "Buy")
        .map(|row| {
            (
                row["trade_date"].as_str().expect("purchase date"),
                row["quantity"].as_i64().expect("purchase quantity"),
                row["price"].as_str().expect("purchase price"),
            )
        })
        .collect();
    buys.sort_unstable();
    buys
}

// The API has no batch list, and an override can leave a batch with no transactions.
async fn batch_count(state: &AppState) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM import_batches")
        .fetch_one(&state.pool)
        .await
        .expect("count import batches")
}

async fn batch_count_with_hash(state: &AppState, csv: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM import_batches WHERE raw_file_hash = ?")
        .bind(raw_file_hash(csv.as_bytes()))
        .fetch_one(&state.pool)
        .await
        .expect("count import batches with the file hash")
}

async fn commit_after_competing_write(
    state: &AppState,
    competing: HeldWrite,
    signal: &LockWaitSignal,
    uri: &'static str,
    csv: &str,
) -> (StatusCode, Value) {
    let state = state.clone();
    let csv = csv.to_owned();
    competing
        .release_when_waiting_or_answered(signal, async move {
            send_bytes(&state, uri, csv.as_bytes()).await
        })
        .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn identical_append_committed_by_another_connection_is_a_duplicate() {
    let csv = avanza_csv(&[STOCK_BUY]);
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("identical-avanza-append", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        let instrument_id = stage_avanza_batch(&mut competing, &csv, &[FIRST_PURCHASE]).await;
        let (status, body) =
            commit_after_competing_write(&state, competing, &signal, AVANZA_COMMIT, &csv).await;
        let batches = batch_count_with_hash(&state, &csv).await;
        let buys = purchases(&transactions_for(&state, instrument_id).await).len();
        file.close().await;
        outcomes.push((status, body, batches, buys));
    }

    for (status, body, batches, buys) in outcomes {
        assert_eq!(
            (status, body["error"]["code"].as_str(), batches, buys),
            (StatusCode::CONFLICT, Some("duplicate_import"), 1, 1),
            "the append is refused as a duplicate after the other connection's commit"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn overlapping_append_committed_by_another_connection_writes_the_shared_purchase_once() {
    let first = avanza_csv(&[STOCK_BUY, STOCK_EXTRA]);
    let second = avanza_csv(&[STOCK_EXTRA, STOCK_LATER]);
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("overlapping-avanza-purchases", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        let instrument_id =
            stage_avanza_batch(&mut competing, &first, &[FIRST_PURCHASE, SHARED_PURCHASE]).await;
        let (status, _) =
            commit_after_competing_write(&state, competing, &signal, AVANZA_COMMIT, &second).await;
        let rows = transactions_for(&state, instrument_id).await;
        file.close().await;
        outcomes.push((status, rows));
    }

    for (status, rows) in outcomes {
        assert_eq!(
            (status, purchases(&rows)),
            (
                StatusCode::OK,
                vec![FIRST_PURCHASE, SHARED_PURCHASE, LATER_PURCHASE],
            ),
            "the shared purchase is written once"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn append_racing_a_closing_sale_asks_for_the_conviction_choice() {
    let first = avanza_csv(&[OPENING_BUY]);
    let second = avanza_csv(&[IMPORTED_SELL]);
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("append-after-manual-sale", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;

        let (opened, body) = send_bytes(&state, AVANZA_COMMIT, first.as_bytes()).await;
        assert_eq!(opened, StatusCode::OK, "import the opening buy: {body}");
        let opening_rows = transactions(&state).await;
        let buy = opening_rows[0]["id"].as_i64().expect("opening buy id");
        let instrument_id = opening_rows[0]["instrument_id"]
            .as_i64()
            .expect("Avanza instrument id");
        let (set, body) = send_json_body(
            &state,
            "PUT",
            &format!("/api/instruments/{instrument_id}/conviction"),
            json!({ "conviction": "High" }),
        )
        .await;
        assert_eq!(set, StatusCode::OK, "set High conviction: {body}");

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        let manual_sell: i64 = sqlx::query_scalar(
            "INSERT INTO transactions
             (instrument_id, type, trade_date, quantity, price, currency, fx_rate_to_base)
             VALUES (?, 'SELL', '2026-02-02', -5, '13', 'USD', '10') RETURNING id",
        )
        .bind(instrument_id)
        .fetch_one(competing.conn())
        .await
        .expect("stage the other connection's manual sell");
        let (status, body) =
            commit_after_competing_write(&state, competing, &signal, AVANZA_COMMIT, &second).await;

        let batches = batch_count(&state).await;
        let mut rows: Vec<_> = transactions_for(&state, instrument_id)
            .await
            .iter()
            .map(|row| row["id"].as_i64().expect("transaction id"))
            .collect();
        rows.sort_unstable();
        let (with_choice, _) = send_bytes(
            &state,
            &format!("{AVANZA_COMMIT}?conviction_keep={STOCK_ISIN}"),
            second.as_bytes(),
        )
        .await;
        file.close().await;
        outcomes.push((status, body, batches, rows, buy, manual_sell, with_choice));
    }

    for (status, body, batches, rows, buy, manual_sell, with_choice) in outcomes {
        assert_eq!(
            (
                status,
                body["error"]["code"].as_str(),
                body["error"]["details"]["closing_positions"][0]["asset_key"].as_str(),
                batches,
                rows,
            ),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                Some("conviction_choice_required"),
                Some(STOCK_ISIN),
                1,
                vec![buy, manual_sell],
            ),
            "the append asks for a conviction choice"
        );
        assert_eq!(
            (with_choice,),
            (StatusCode::OK,),
            "the commit with a choice is accepted"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "fixed by atomic ledger writes"]
async fn identical_sharesight_commit_by_another_connection_is_a_duplicate() {
    let mut outcomes = Vec::new();
    for mode in JournalMode::BOTH {
        let mut file = SharedLedgerFile::new("identical-sharesight-commit", mode).await;
        let (state, signal) = file.state_a_with_lock_signal().await;
        let pool_b = file.pool_b().await;

        let mut competing = HeldWrite::begin(&pool_b, LockKind::Immediate).await;
        stage_sharesight_batch(&mut competing).await;
        let (status, body) = commit_after_competing_write(
            &state,
            competing,
            &signal,
            SHARESIGHT_COMMIT,
            SHARESIGHT_INDEX_BUY,
        )
        .await;
        let batches = batch_count(&state).await;
        file.close().await;
        outcomes.push((status, body, batches));
    }

    for (status, body, batches) in outcomes {
        assert_eq!(
            (status, body["error"]["code"].as_str(), batches),
            (StatusCode::CONFLICT, Some("duplicate_import"), 1),
            "the Sharesight commit is refused as a duplicate after the other connection's commit"
        );
    }
}

#[tokio::test]
async fn duplicate_override_still_records_a_second_avanza_batch() {
    let state = test_state().await;
    let csv = avanza_csv(&[STOCK_BUY]);
    let (first, body) = send_bytes(&state, AVANZA_COMMIT, csv.as_bytes()).await;
    assert_eq!(first, StatusCode::OK, "import the first batch: {body}");

    let (status, _) = send_bytes(
        &state,
        &format!("{AVANZA_COMMIT}?allow_duplicate=true"),
        csv.as_bytes(),
    )
    .await;
    let batches = batch_count_with_hash(&state, &csv).await;
    let buys = purchases(&transactions(&state).await).len();
    assert_eq!(
        (status, batches, buys),
        (StatusCode::OK, 2, 1),
        "the duplicate override records a second batch and no second purchase"
    );
}

#[tokio::test]
async fn appends_complete_on_a_one_connection_ledger() {
    let state = race_state().await;
    let csv = avanza_csv(&[STOCK_BUY]);
    let (avanza, _) = send_bytes(&state, AVANZA_COMMIT, csv.as_bytes()).await;
    let (sharesight, _) =
        send_bytes(&state, SHARESIGHT_COMMIT, SHARESIGHT_INDEX_BUY.as_bytes()).await;

    assert_eq!(
        (avanza, sharesight),
        (StatusCode::OK, StatusCode::OK),
        "appends complete on a one-connection ledger"
    );
}

#[tokio::test]
#[ignore = "fixed by atomic ledger writes"]
async fn identical_overlapping_avanza_appends_record_one_batch() {
    let state = race_state().await;
    let csv = avanza_csv(&[STOCK_BUY]);
    let ((first, _), (second, _)) = tokio::join!(
        send_bytes(&state, AVANZA_COMMIT, csv.as_bytes()),
        send_bytes(&state, AVANZA_COMMIT, csv.as_bytes()),
    );
    let mut statuses = [first.as_u16(), second.as_u16()];
    statuses.sort_unstable();
    let batches = batch_count(&state).await;
    let buys = purchases(&transactions(&state).await).len();

    assert_eq!(
        (statuses, batches, buys),
        ([200, 409], 1, 1),
        "identical overlapping Avanza appends record one batch and one purchase"
    );
}

#[tokio::test]
#[ignore = "fixed by atomic ledger writes"]
async fn overlapping_avanza_appends_write_the_shared_purchase_once() {
    let state = race_state().await;
    let first = avanza_csv(&[STOCK_BUY, STOCK_EXTRA]);
    let second = avanza_csv(&[STOCK_EXTRA, STOCK_LATER]);
    let ((first_status, _), (second_status, _)) = tokio::join!(
        send_bytes(&state, AVANZA_COMMIT, first.as_bytes()),
        send_bytes(&state, AVANZA_COMMIT, second.as_bytes()),
    );
    let rows = transactions(&state).await;

    assert_eq!(
        (first_status, second_status, purchases(&rows)),
        (
            StatusCode::OK,
            StatusCode::OK,
            vec![FIRST_PURCHASE, SHARED_PURCHASE, LATER_PURCHASE],
        ),
        "overlapping Avanza appends write the shared purchase once"
    );
}

#[tokio::test]
#[ignore = "fixed by atomic ledger writes"]
async fn identical_overlapping_sharesight_commits_record_one_batch() {
    let state = race_state().await;
    let ((first, _), (second, _)) = tokio::join!(
        send_bytes(&state, SHARESIGHT_COMMIT, SHARESIGHT_INDEX_BUY.as_bytes()),
        send_bytes(&state, SHARESIGHT_COMMIT, SHARESIGHT_INDEX_BUY.as_bytes()),
    );
    let mut statuses = [first.as_u16(), second.as_u16()];
    statuses.sort_unstable();
    let batches = batch_count(&state).await;

    assert_eq!(
        (statuses, batches),
        ([200, 409], 1),
        "identical overlapping Sharesight commits record one batch"
    );
}
