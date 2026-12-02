use crate::db::{import_batches, testing};

use super::{load_refresh_inputs, load_refresh_inputs_in_tx};

#[tokio::test]
async fn loader_splits_batch_rows_from_manual_rows() {
    let pool = testing::memory_pool().await;
    let mut tx = pool.begin().await.unwrap();
    let instrument_id: i64 = sqlx::query_scalar(
        "INSERT INTO instruments (symbol, exchange, name, type, currency, isin) \
         VALUES ('US0000000001', 'AVANZA', 'Example Security', 'STOCK', 'USD', 'US0000000001') \
         RETURNING id",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let batch =
        import_batches::insert_in_tx(&mut tx, "AVANZA", "2026-04-11T00:00:00Z", "example-a")
            .await
            .unwrap();
    let other_batch =
        import_batches::insert_in_tx(&mut tx, "AVANZA", "2026-04-12T00:00:00Z", "example-b")
            .await
            .unwrap();
    for (id, import_batch_id) in [(7_i64, Some(batch)), (8, None), (9, Some(other_batch))] {
        sqlx::query(
            "INSERT INTO transactions \
             (id, instrument_id, type, trade_date, quantity, price, currency, note, import_batch_id) \
             VALUES (?, ?, 'BUY', '2026-04-10', 2, '12', 'USD', 'example note', ?)",
        )
        .bind(id)
        .bind(instrument_id)
        .bind(import_batch_id)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    let in_tx = load_refresh_inputs_in_tx(&mut tx, batch).await.unwrap();
    tx.commit().await.unwrap();
    let from_pool = load_refresh_inputs(&pool, batch).await.unwrap();

    for inputs in [in_tx, from_pool] {
        assert_eq!(inputs.batch_id, batch);
        assert_eq!(inputs.max_existing_id, 9);
        assert_eq!(inputs.batch_rows.len(), 1);
        assert_eq!(inputs.batch_rows[0].0.ledger.id, 7);
        assert_eq!(inputs.batch_rows[0].0.note.as_deref(), Some("example note"));
        assert_eq!(
            inputs
                .other_rows
                .iter()
                .map(|row| (row.0.ledger.id, row.0.import_batch_id))
                .collect::<Vec<_>>(),
            [(8, None), (9, Some(other_batch))],
        );
    }
}
