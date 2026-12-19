use std::collections::{BTreeMap, BTreeSet};

use axum::http::StatusCode;
use sqlx::SqlitePool;

use crate::api::ApiError;
use crate::db::import_batches;
use crate::db::instruments::{self, NewInstrument};
use crate::db::transactions::{self, NewImportTransaction, SettlementFields};
use crate::domain;
use crate::import::core::covered_period::RefreshRefusal;
use crate::import::core::outcome::{InstrumentKey, MappedRow, PreparedImport, RowNote};
use crate::import::core::plan::{build_plan, exclude_assets, ImportPlan};
use crate::import::core::refresh_diff::{KeepReason, RefreshDiff, RefreshInsert, RemovalReason};
use crate::import::core::refresh_plan::build_refresh_plan;
use crate::import::core::security_currency::{file_currency_rows, is_trade, row_currency};
use crate::import::now_iso8601;
use crate::import::plan_context::load_append_context;
use crate::import::refresh_inputs::load_refresh_context_in_tx;
use crate::import::validation::{reject_on_errors, resolve_conviction_choices, ConvictionChoices};
use crate::ledger_writes::{refuse_busy_before_write, LedgerWrite};

fn identity_conflict(isin: &str, symbol: &str) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "instrument_identity_conflict",
        format!("ISIN {isin} and symbol {symbol} resolve to different instruments"),
    )
}

async fn resolve_buy_sell_instrument(
    conn: &mut sqlx::sqlite::SqliteConnection,
    refresh_log_source: Option<&str>,
    key: &InstrumentKey,
) -> Result<i64, ApiError> {
    if let Some(isin) = &key.isin {
        let by_isin = instruments::find_by_isin_in_tx(conn, isin).await?;
        let by_symbol =
            instruments::find_by_exchange_symbol_in_tx(conn, &key.exchange, &key.symbol).await?;
        match (by_isin, by_symbol) {
            (Some(isin_row), Some(symbol_row)) if isin_row.id != symbol_row.id => {
                if let Some(source) = refresh_log_source {
                    crate::engine_error!(
                        "import [{source}]: identity conflict isin={isin} symbol={}",
                        key.symbol
                    );
                } else {
                    crate::engine_error!(
                        "import append: identity conflict instrument_id={} conflicting_instrument_id={}",
                        isin_row.id,
                        symbol_row.id
                    );
                }
                return Err(identity_conflict(isin, &key.symbol));
            }
            (Some(row), _) => return Ok(row.id),
            (None, Some(row)) => match row.isin.as_deref() {
                None => {
                    let row = instruments::update_isin_in_tx(conn, row.id, isin).await?;
                    return Ok(row.id);
                }
                Some(stored) if stored.eq_ignore_ascii_case(isin) => return Ok(row.id),
                Some(_) => {
                    if let Some(source) = refresh_log_source {
                        crate::engine_error!(
                            "import [{source}]: identity conflict isin={isin} symbol={}",
                            key.symbol
                        );
                    } else {
                        crate::engine_error!(
                            "import append: identity conflict instrument_id={}",
                            row.id
                        );
                    }
                    return Err(identity_conflict(isin, &key.symbol));
                }
            },
            (None, None) => {}
        }
    }

    let (row, _created) = instruments::upsert_in_tx(
        conn,
        &NewInstrument {
            symbol: key.symbol.clone(),
            exchange: key.exchange.clone(),
            name: key.name.clone(),
            kind: "STOCK".to_string(),
            currency: key.currency.clone(),
            isin: key.isin.clone(),
        },
    )
    .await?;
    Ok(row.id)
}

async fn resolve_split_instrument(
    conn: &mut sqlx::sqlite::SqliteConnection,
    refresh_log_source: Option<&str>,
    row: &MappedRow,
    non_split_resolved: &BTreeMap<String, i64>,
) -> Result<i64, ApiError> {
    let key = &row.instrument;
    if let Some(id) = non_split_resolved.get(&key.asset_key()).copied() {
        return Ok(id);
    }
    if let Some(isin) = &key.isin {
        if let Some(existing) = instruments::find_by_isin_in_tx(conn, isin).await? {
            return Ok(existing.id);
        }
    } else if let Some(existing) =
        instruments::find_by_exchange_symbol_in_tx(conn, &key.exchange, &key.symbol).await?
    {
        return Ok(existing.id);
    }

    if let Some(source) = refresh_log_source {
        crate::engine_error!(
            "import [{source}]: split_without_position isin={:?} symbol={}",
            key.isin,
            key.symbol
        );
    } else {
        crate::engine_error!(
            "import append: split_without_position instrument_id=none row={}",
            row.source_row_number
        );
    }
    Err(ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "split_without_position",
        "A split requires an existing position.".to_string(),
    ))
}

/// Two-pass instrument resolution: non-split rows first, then splits.
///
/// Returns `(id_by_asset_key, key_by_instrument_id)`.
async fn resolve_instruments_for_mapped_rows(
    conn: &mut sqlx::sqlite::SqliteConnection,
    refresh_log_source: Option<&str>,
    mapped: &[&MappedRow],
) -> Result<(BTreeMap<String, i64>, BTreeMap<i64, String>), ApiError> {
    let mut id_by_asset_key: BTreeMap<String, i64> = BTreeMap::new();
    let mut key_by_instrument_id: BTreeMap<i64, String> = BTreeMap::new();

    // Resolve trades before dividends. Ledger rows are inserted in their original order.
    let currency_rows = file_currency_rows(mapped);
    let trades = mapped.iter().filter(|row| is_trade(row));
    let dividends = mapped
        .iter()
        .filter(|row| row.proposed.kind == domain::TransactionKind::Dividend);
    for row in trades.chain(dividends) {
        let key = row.instrument.asset_key();
        if !id_by_asset_key.contains_key(&key) {
            let mut instrument = row.instrument.clone();
            instrument.currency = row_currency(currency_rows[&key]).to_string();
            let instrument_id =
                resolve_buy_sell_instrument(conn, refresh_log_source, &instrument).await?;
            id_by_asset_key.insert(key.clone(), instrument_id);
            key_by_instrument_id
                .entry(instrument_id)
                .or_insert_with(|| key.clone());
        }
    }

    // Pass 2: resolve Split instruments against already-resolved or existing instruments
    for row in mapped {
        if row.proposed.kind != domain::TransactionKind::Split {
            continue;
        }
        let instrument_id =
            resolve_split_instrument(conn, refresh_log_source, row, &id_by_asset_key).await?;
        let key = row.instrument.asset_key();
        id_by_asset_key.entry(key.clone()).or_insert(instrument_id);
        key_by_instrument_id
            .entry(instrument_id)
            .or_insert_with(|| key.clone());
    }

    Ok((id_by_asset_key, key_by_instrument_id))
}

pub(crate) struct AppendRequest<'a> {
    pub source: &'a str,
    pub hash: &'a str,
    pub prepared: &'a PreparedImport,
    pub excluded: &'a BTreeSet<String>,
    pub allow_duplicate: bool,
    pub conviction: &'a ConvictionChoices,
}

/// Plan and write one append against the ledger protected by the write lock.
pub(crate) async fn append_batch(
    pool: &SqlitePool,
    request: AppendRequest<'_>,
) -> Result<(i64, ImportPlan), ApiError> {
    let source = request.source;
    let mut write = LedgerWrite::begin(pool, format!("import append [{source}]")).await?;
    let conn = write.conn();
    let context = load_append_context(conn).await?;
    let effective = exclude_assets(request.prepared, request.excluded);
    let plan = build_plan(&effective, &context.plan);
    reject_on_errors(&plan.errors)?;

    let duplicate = import_batches::find_by_hash_in_tx(conn, request.hash).await?;
    if let Some(existing) = duplicate.as_ref().filter(|_| !request.allow_duplicate) {
        return Err(duplicate_conflict(existing.id));
    }

    if plan.new_mapped_rows.is_empty() && !(request.allow_duplicate && duplicate.is_some()) {
        return Err(ApiError::bad_request(
            "nothing_to_import",
            "No new rows to import for the selected securities.",
        ));
    }

    let closing = context.closing_positions(&plan.new_mapped_rows);
    let conviction_to_other_ids = resolve_conviction_choices(&closing, request.conviction)?;

    let batch_id = import_batches::insert_in_tx(conn, source, &now_iso8601(), request.hash).await?;
    let mapped_refs: Vec<_> = plan.new_mapped_rows.iter().collect();
    let (id_by_asset_key, _) =
        resolve_instruments_for_mapped_rows(conn, None, &mapped_refs).await?;
    let mut affected: BTreeSet<i64> = BTreeSet::new();

    for row in &plan.new_mapped_rows {
        let instrument_id = id_by_asset_key[&row.instrument.asset_key()];
        affected.insert(instrument_id);
        insert_mapped_row(conn, batch_id, instrument_id, row).await?;
    }

    for instrument_id in affected {
        let ledger = transactions::ledger_for_instrument_in_tx(conn, instrument_id).await?;
        domain::derive_position(&ledger).map_err(|error| {
            crate::engine_error!(
                "import append: derive_position failed for instrument_id={instrument_id} code={}",
                error.code()
            );
            ApiError::from(error)
        })?;
    }

    apply_conviction_to_other(conn, &conviction_to_other_ids).await?;
    write.commit().await?;

    let rows_written = plan.new_mapped_rows.len();
    let rows_already_imported: usize = plan
        .assets
        .iter()
        .chain(&plan.already_imported_assets)
        .map(|asset| {
            asset.already_imported_buys
                + asset.already_imported_sells
                + asset.already_imported_splits
                + asset.already_imported_dividends
        })
        .sum();
    crate::engine_info!(
        "import append [{source}] batch={batch_id} rows_written={rows_written} rows_already_imported={rows_already_imported}"
    );
    Ok((batch_id, plan))
}

fn duplicate_conflict(batch_id: i64) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "duplicate_import",
        format!("file already imported as batch {batch_id}"),
    )
    .with_details(serde_json::json!({
        "duplicate_of_batch_id": batch_id
    }))
}

/// Remove a batch only if all affected ledgers still derive without its rows.
pub(crate) async fn rollback_batch(pool: &SqlitePool, batch_id: i64) -> Result<u64, ApiError> {
    let mut write = LedgerWrite::begin(pool, format!("rollback import batch {batch_id}")).await?;
    let conn = write.conn();
    if import_batches::find_in_tx(conn, batch_id).await?.is_none() {
        return Err(ApiError::not_found("import batch", batch_id));
    }

    let affected = transactions::instrument_ids_for_batch(conn, batch_id).await?;
    let removed = transactions::delete_batch_in_tx(conn, batch_id).await?;

    for instrument_id in affected {
        let ledger = transactions::ledger_for_instrument_in_tx(conn, instrument_id).await?;
        domain::derive_position(&ledger).map_err(ApiError::from)?;
    }

    let deleted = import_batches::delete_in_tx(conn, batch_id).await?;
    if deleted == 0 {
        return Err(ApiError::not_found("import batch", batch_id));
    }

    write.commit().await?;
    Ok(removed)
}

async fn apply_conviction_to_other(
    tx: &mut sqlx::SqliteConnection,
    conviction_to_other_ids: &BTreeSet<i64>,
) -> Result<(), ApiError> {
    for &instrument_id in conviction_to_other_ids {
        instruments::update_conviction_in_tx(tx, instrument_id, "OTHER").await?;
    }
    Ok(())
}

async fn insert_mapped_row(
    tx: &mut sqlx::SqliteConnection,
    batch_id: i64,
    instrument_id: i64,
    row: &MappedRow,
) -> Result<(), ApiError> {
    let signed = domain::validate(&row.proposed).map_err(ApiError::from)?;
    let quantity_to_store = if row.proposed.kind == domain::TransactionKind::Dividend {
        row.proposed.quantity
    } else {
        signed
    };
    let brokerage_currency = row.proposed.brokerage_base.map(|_| "SEK".to_string());
    transactions::insert_in_tx(
        tx,
        &NewImportTransaction {
            instrument_id,
            kind: row.proposed.kind,
            trade_date: row.proposed.trade_date,
            quantity: quantity_to_store,
            price: row.proposed.price,
            dividend_per_share: row.proposed.dividend_per_share,
            currency: row.proposed.currency.clone(),
            fx_rate_to_base: row.proposed.fx_rate_to_base,
            brokerage: row.proposed.brokerage_base,
            brokerage_currency,
            source_value: row.source_value,
            source_currency: row.source_currency.clone(),
            note: row.note.clone(),
            import_batch_id: batch_id,
        },
    )
    .await?;
    Ok(())
}

pub(crate) struct RefreshRequest<'a> {
    pub batch_id: i64,
    pub hash: &'a str,
    pub prepared: &'a PreparedImport,
    pub excluded: &'a BTreeSet<String>,
    pub confirm_changes: Option<&'a str>,
    pub conviction: &'a ConvictionChoices,
}

pub(crate) struct AppliedRefresh {
    pub inserts: Vec<RefreshInsert>,
    pub warnings: Vec<RowNote>,
    pub removed: usize,
    pub redated: usize,
    pub filled: usize,
}

pub(crate) fn refresh_refusal_error(refusal: RefreshRefusal) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        refusal.code(),
        refusal.message(),
    )
}

/// Apply the previewed Avanza changes to the latest batch in a single write.
pub(crate) async fn refresh_batch(
    pool: &SqlitePool,
    request: RefreshRequest<'_>,
) -> Result<AppliedRefresh, ApiError> {
    let source = "AVANZA";
    let expected_batch_id = request.batch_id;
    let operation = format!("Avanza refresh batch={expected_batch_id}");
    // Pre-check: verify expected_batch_id is still the latest live batch for this source.
    let mut precheck_conn = pool
        .acquire()
        .await
        .map_err(|error| refuse_busy_before_write(error.into(), &operation))?;
    let latest = import_batches::find_latest_by_source_in_tx(&mut precheck_conn, source)
        .await
        .map_err(|error| refuse_busy_before_write(error, &operation))?;
    let latest_id = match latest.as_ref().map(|b| b.id) {
        Some(id) => id,
        None => {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "replace_batch_not_found",
                format!("no {source} batch found; use append to create the first"),
            ));
        }
    };
    if latest_id != expected_batch_id {
        let exists = import_batches::find_in_tx(&mut precheck_conn, expected_batch_id)
            .await
            .map_err(|error| refuse_busy_before_write(error, &operation))?;
        let wrong_source = exists
            .as_ref()
            .is_some_and(|b| !b.source.eq_ignore_ascii_case(source));
        if exists.is_none() || wrong_source {
            return Err(ApiError::new(
                StatusCode::NOT_FOUND,
                "replace_batch_not_found",
                format!("import batch {expected_batch_id} not found or is not {source}"),
            ));
        }
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "replace_candidate_changed",
            format!(
                "a newer {source} batch {latest_id} appeared after preview; re-preview to continue"
            ),
        )
        .with_details(serde_json::json!({
            "expected_batch_id": expected_batch_id,
            "actual_latest_id": latest_id,
        })));
    }

    // Return the single pre-check connection before starting the write.
    drop(precheck_conn);
    let mut write = LedgerWrite::begin(pool, operation).await?;
    let conn = write.conn();

    // Verify batch still exists and has the correct source inside the transaction
    let batch = import_batches::find_in_tx(conn, expected_batch_id)
        .await?
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "replace_batch_not_found",
                format!("import batch {expected_batch_id} not found"),
            )
        })?;
    if !batch.source.eq_ignore_ascii_case(source) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "replace_batch_wrong_source",
            format!(
                "batch {expected_batch_id} has source {} not {source}",
                batch.source
            ),
        ));
    }

    // Re-verify inside the transaction that expected_batch_id is still the
    // latest live batch for this source, closing the TOCTOU window between the
    // pre-check above and this transaction.
    let latest_in_tx_id = import_batches::find_latest_by_source_in_tx(conn, source)
        .await?
        .map(|b| b.id);
    if latest_in_tx_id != Some(expected_batch_id) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "replace_candidate_changed",
            format!("a newer {source} batch appeared after preview; re-preview to continue"),
        )
        .with_details(serde_json::json!({
            "expected_batch_id": expected_batch_id,
            "actual_latest_id": latest_in_tx_id,
        })));
    }

    let context = load_refresh_context_in_tx(conn, expected_batch_id).await?;
    let plan = build_refresh_plan(
        request.prepared,
        &context.plan,
        &context.inputs,
        request.excluded,
    );
    let diff = plan
        .changes
        .as_ref()
        .map_err(|&refusal| refresh_refusal_error(refusal))?;
    check_change_token(diff, request.confirm_changes)?;
    reject_on_errors(&plan.errors)?;
    let closing = context.closing_positions(&plan);
    let conviction_to_other = resolve_conviction_choices(&closing, request.conviction)?;
    let diff = plan.changes.map_err(refresh_refusal_error)?;

    apply_refresh_diff(conn, expected_batch_id, source, &diff).await?;
    apply_conviction_to_other(conn, &conviction_to_other).await?;
    import_batches::update_metadata_in_tx(conn, expected_batch_id, &now_iso8601(), request.hash)
        .await?;

    write.commit().await?;

    let removed = diff.removals.len();
    let redated = diff
        .removals
        .iter()
        .filter(|removal| matches!(removal.reason, RemovalReason::Redated { .. }))
        .count();
    let filled = diff.fills.len();
    let kept = diff.kept.len();
    let inserted = diff.inserts.len();
    let confirmed = removed - redated;
    let kept_out_of_scope = [
        KeepReason::Deselected,
        KeepReason::Unmentioned,
        KeepReason::AbsentKind,
        KeepReason::OutOfPeriod,
    ]
    .iter()
    .map(|reason| diff.kept_counts.get(reason).copied().unwrap_or_default())
    .sum::<usize>();
    let period = plan
        .scope
        .period
        .expect("successful refresh has a covered period");
    crate::engine_info!(
        "Avanza refresh batch={expected_batch_id} period={}..{} kept={kept} inserted={inserted} removed={removed} redated={redated} confirmed={confirmed} filled={filled} kept_out_of_scope={kept_out_of_scope}",
        period.first,
        period.last,
    );

    Ok(AppliedRefresh {
        inserts: diff.inserts,
        warnings: plan.warnings,
        removed,
        redated,
        filled,
    })
}

fn check_change_token(diff: &RefreshDiff, confirmed: Option<&str>) -> Result<(), ApiError> {
    match (diff.change_token().as_deref(), confirmed) {
        (Some(_), None) => Err(ApiError::conflict(
            "refresh_changes_unconfirmed",
            "Confirm the proposed refresh changes before committing.",
        )),
        (expected, supplied) if expected != supplied => Err(ApiError::conflict(
            "refresh_changes_changed",
            "The proposed refresh changes have changed. Preview the export again.",
        )),
        _ => Ok(()),
    }
}

async fn apply_refresh_diff(
    tx: &mut sqlx::SqliteConnection,
    batch_id: i64,
    source: &str,
    diff: &RefreshDiff,
) -> Result<(), ApiError> {
    let mapped: Vec<_> = diff.inserts.iter().map(|insert| &insert.row).collect();
    let (id_by_asset_key, mut affected) =
        resolve_instruments_for_mapped_rows(tx, Some(source), &mapped).await?;

    for removal in &diff.removals {
        let row = &removal.row.0;
        transactions::delete_batch_row_in_tx(tx, batch_id, row.ledger.id).await?;
        affected.insert(row.instrument_id, removal.asset_key.clone());
    }
    for fill in &diff.fills {
        let row = &fill.row.0;
        transactions::fill_settlement_in_tx(
            tx,
            batch_id,
            row.ledger.id,
            SettlementFields {
                fx_rate_to_base: fill.fx_rate_to_base,
                source_value: fill.source_value,
                source_currency: fill.source_currency.as_deref(),
                brokerage: fill.brokerage,
                brokerage_currency: fill.brokerage_currency.as_deref(),
            },
        )
        .await?;
        affected.insert(row.instrument_id, fill.asset_key.clone());
    }
    for insert in &diff.inserts {
        let instrument_id = id_by_asset_key[&insert.row.instrument.asset_key()];
        if insert.instrument_id.is_some_and(|id| id != instrument_id) {
            return Err(ApiError::conflict(
                "refresh_changes_changed",
                "The instrument for a proposed refresh row has changed. Preview the export again.",
            ));
        }
        insert_mapped_row(tx, batch_id, instrument_id, &insert.row).await?;
    }

    for (instrument_id, asset_key) in affected {
        let ledger = transactions::ledger_for_instrument_in_tx(tx, instrument_id).await?;
        if let Err(error) = domain::derive_position(&ledger) {
            return Err(ApiError::conflict(
                "refresh_would_invalidate_ledger",
                format!(
                    "refresh would invalidate ledger for {asset_key}: {}",
                    error.code()
                ),
            )
            .with_details(serde_json::json!({
                "instrument_id": instrument_id,
                "asset_key": asset_key,
                "ledger_error": error.code(),
            })));
        }
    }
    Ok(())
}
