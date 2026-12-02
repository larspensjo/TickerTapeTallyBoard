use axum::{
    extract::{Path, State},
    Json,
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::api::{extract::ApiJson, ApiError};
use crate::db::import_ignore_list::{self, IgnoreOutcome};
use crate::import::core::ignore_list::{normalize_isin, IgnoreEntry};
use crate::state::AppState;

#[derive(Deserialize)]
pub(super) struct IgnoreRequest {
    name: String,
}

#[derive(Serialize)]
pub(super) struct IgnoreEntryDto {
    isin: String,
    name: String,
    ignored_on: NaiveDate,
}

impl From<IgnoreEntry> for IgnoreEntryDto {
    fn from(entry: IgnoreEntry) -> Self {
        Self {
            isin: entry.isin,
            name: entry.name,
            ignored_on: entry.ignored_on,
        }
    }
}

#[derive(Serialize)]
pub(super) struct UnignoreResult {
    removed: bool,
}

pub(super) async fn put(
    State(state): State<AppState>,
    Path(isin): Path<String>,
    ApiJson(body): ApiJson<IgnoreRequest>,
) -> Result<Json<IgnoreEntryDto>, ApiError> {
    save(&state, &isin, &body.name)
        .await
        .map(|entry| Json(entry.into()))
        .inspect_err(|error| log_failure("PUT", &isin, error))
}

async fn save(state: &AppState, isin: &str, name: &str) -> Result<IgnoreEntry, ApiError> {
    crate::api::reject_demo_mutation(state)?;
    let isin =
        normalize_isin(isin).map_err(|_| ApiError::bad_request("invalid_isin", "Invalid ISIN."))?;
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(ApiError::bad_request(
            "invalid_name",
            "Name must be 1–200 characters.",
        ));
    }

    // Read back the saved entry in the same transaction so the response has the
    // first ignored day even when another ignore or un-ignore arrives concurrently.
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?;
    let outcome =
        import_ignore_list::ignore_if_unused(&mut *tx, &isin, name, state.clock.today()).await?;
    if outcome == IgnoreOutcome::HasLedgerRows {
        return Err(ApiError::conflict(
            "ignore_has_ledger_rows",
            "This security has ledger transactions.",
        ));
    }
    let entry = import_ignore_list::find(&mut *tx, &isin).await?;
    tx.commit()
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?;
    crate::engine_info!("PUT /api/import/avanza/ignore-list/{isin} saved");
    Ok(entry)
}

pub(super) async fn delete(
    State(state): State<AppState>,
    Path(isin): Path<String>,
) -> Result<Json<UnignoreResult>, ApiError> {
    remove(&state, &isin)
        .await
        .map(|removed| Json(UnignoreResult { removed }))
        .inspect_err(|error| log_failure("DELETE", &isin, error))
}

async fn remove(state: &AppState, isin: &str) -> Result<bool, ApiError> {
    crate::api::reject_demo_mutation(state)?;
    let isin =
        normalize_isin(isin).map_err(|_| ApiError::bad_request("invalid_isin", "Invalid ISIN."))?;
    let removed = import_ignore_list::unignore(&state.pool, &isin).await?;
    if removed {
        crate::engine_info!("DELETE /api/import/avanza/ignore-list/{isin} removed");
    }
    Ok(removed)
}

pub(super) fn log_failure(method: &str, isin: &str, error: &ApiError) {
    let code = error.code();
    let status = error.status();
    let message =
        format!("{method} /api/import/avanza/ignore-list/{{isin}} isin={isin:?} code={code}");
    if status.is_server_error() {
        crate::engine_error!("{message}");
    } else if status.is_client_error() {
        crate::engine_warn!("{message}");
    }
}
