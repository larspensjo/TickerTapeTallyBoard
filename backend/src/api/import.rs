use std::collections::{BTreeMap, BTreeSet};

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::{Deserialize, Serialize};

use crate::api::extract::ImportBody;
use crate::api::instruments::ConvictionDto;
use crate::api::ApiError;
use crate::db::{import_batches, import_ignore_list, instruments, transactions};
use crate::domain::{self, ConvictionLevel, TransactionKind};
use crate::import::avanza::mapper::to_prepared as avanza_prepared;
use crate::import::avanza::parser::parse_report as parse_avanza_report;
use crate::import::core::conviction_guard::{
    closing_convicted_positions, net_quantity, predicted_quantity_append, ClosingConvictedPosition,
    GuardInstrument,
};
use crate::import::core::covered_period::{refresh_refusal, ExportScope};
use crate::import::core::ignore_list::{
    can_ignore, default_exclusion_with_ignored, ignored_view, IgnoredSecurity,
};
use crate::import::core::outcome::{
    InstrumentKey, MappedRow, ParseError, PreparedImport, RowNote, RowOutcome,
};
use crate::import::core::plan::{
    build_plan, exclude_assets, known_asset_keys, retained_source_counts, AssetGroup,
    ExistingInstrument, ImportPlan, PlanContext,
};
use crate::import::core::refresh_plan::{build_refresh_plan, RefreshAssetGroup, RefreshPlan};
use crate::import::core::writer::{
    refresh_batch, refresh_refusal_error, write_batch, RefreshRequest,
};
use crate::import::raw_file_hash;
use crate::import::refresh_inputs::load_refresh_context_in_tx;
use crate::import::sharesight::adapter::to_prepared as sharesight_prepared;
use crate::import::sharesight::parser::parse_report;
use crate::import::validation::{
    parse_asset_key_set, reject_on_errors, resolve_conviction_choices, ConvictionChoices,
};
use crate::state::AppState;

mod refresh_preview;
use refresh_preview::{CoveredPeriodDto, RefreshPreviewDto};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum PreviewMode {
    #[default]
    Append,
    Refresh,
}

#[derive(Debug, Deserialize)]
pub struct PreviewParams {
    exclude: Option<String>,
    mode: Option<PreviewMode>,
}

#[derive(Debug, Default, Serialize)]
pub struct ImportPreview {
    mode: PreviewMode,
    pub covered_period: Option<CoveredPeriodDto>,
    pub accounts: Vec<String>,
    pub refresh: Option<RefreshPreviewDto>,
    pub excluded: Vec<String>,
    pub metadata: Option<PreviewMetadata>,
    pub counts: PreviewCounts,
    pub assets: Vec<AssetGroupDto>,
    pub already_imported_assets: Vec<AssetGroupDto>,
    pub ignored: Vec<IgnoredSecurityDto>,
    pub new_instruments: Vec<NewInstrumentDto>,
    pub warnings: Vec<RowNoteDto>,
    pub errors: Vec<RowNoteDto>,
    pub duplicate_of_batch_id: Option<i64>,
    /// Batch id that a subsequent Avanza refresh commit should target.
    /// Null when no prior Avanza batch exists (first import).
    pub replace_candidate_batch_id: Option<i64>,
    /// Non-blocking warning when multiple live Avanza batches exist.
    pub replace_candidate_warning: Option<String>,
    /// Convicted open positions this import would close. When non-empty the
    /// commit must carry a keep/clear choice for every listed asset key.
    pub conviction_close_positions: Vec<ConvictionClosePositionDto>,
}

#[derive(Debug, Serialize)]
pub struct ConvictionClosePositionDto {
    pub instrument_id: i64,
    pub asset_key: String,
    pub symbol: String,
    pub conviction: ConvictionDto,
}

impl ConvictionClosePositionDto {
    fn from_position(position: &ClosingConvictedPosition) -> Self {
        Self {
            instrument_id: position.instrument_id,
            asset_key: position.asset_key.clone(),
            symbol: position.symbol.clone(),
            conviction: ConvictionDto::from_level(position.conviction),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PreviewMetadata {
    pub title: String,
    pub date_from: String,
    pub date_to: String,
}

#[derive(Debug, Serialize, Default)]
pub struct PreviewCounts {
    pub rows: usize,
    pub buys: usize,
    pub sells: usize,
    pub splits: usize,
    pub dividends: usize,
    pub new_instruments: usize,
    pub skipped: usize,
    pub warnings: usize,
    pub errors: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct AssetGroupDto {
    pub asset_key: String,
    pub name: String,
    pub currency: String,
    pub buys: usize,
    pub sells: usize,
    pub splits: usize,
    pub dividends: usize,
    pub already_imported_buys: usize,
    pub already_imported_sells: usize,
    pub already_imported_splits: usize,
    pub already_imported_dividends: usize,
    pub default_selected: bool,
    pub skipped_reason: Option<String>,
    pub warnings: Vec<RowNoteDto>,
    pub errors: Vec<RowNoteDto>,
    pub is_new_instrument: bool,
    pub can_ignore: bool,
    pub will_remove: usize,
    pub redated: usize,
    pub filled: usize,
    pub kept_out_of_period: usize,
    pub has_proposed_change: bool,
}

#[derive(Debug, Serialize)]
pub struct IgnoredSecurityDto {
    isin: String,
    name: String,
    ignored_on: chrono::NaiveDate,
    asset_keys: BTreeSet<String>,
    rows_after_ignored: usize,
    has_ledger_rows: bool,
    default_selected: bool,
    skipped_reason: Option<String>,
}

impl From<IgnoredSecurity> for IgnoredSecurityDto {
    fn from(security: IgnoredSecurity) -> Self {
        Self {
            isin: security.isin,
            name: security.name,
            ignored_on: security.ignored_on,
            asset_keys: security.asset_keys,
            rows_after_ignored: security.rows_after_ignored,
            has_ledger_rows: security.has_ledger_rows,
            default_selected: security.default_selected,
            skipped_reason: security.skipped_reason,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct NewInstrumentDto {
    pub exchange: String,
    pub symbol: String,
    pub name: String,
    pub currency: String,
    pub isin: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RowNoteDto {
    pub row: Option<usize>,
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct CommitParams {
    #[serde(default)]
    pub allow_duplicate: bool,
    #[serde(default)]
    pub exclude: Option<String>,
    /// `replace` triggers refresh mode; `append` (or absent) uses legacy append.
    pub mode: Option<String>,
    /// Required when `mode=replace`; the batch id returned by preview.
    pub replace_batch_id: Option<i64>,
    pub confirm_changes: Option<String>,
    /// Comma-separated asset keys whose conviction the user keeps despite the
    /// import closing the position.
    #[serde(default)]
    pub conviction_keep: Option<String>,
    /// Comma-separated asset keys whose conviction the user clears to `Other`
    /// as part of this commit.
    #[serde(default)]
    pub conviction_to_other: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ImportResult {
    pub batch_id: i64,
    pub rollback_available: bool,
    pub removed: usize,
    pub redated: usize,
    pub filled: usize,
    pub counts: PreviewCounts,
    pub warnings: Vec<RowNoteDto>,
}

#[derive(Debug, Serialize)]
pub struct RollbackResult {
    pub batch_id: i64,
    pub removed: u64,
}

pub async fn sharesight_preview(
    State(state): State<AppState>,
    ImportBody(bytes): ImportBody,
) -> Result<Json<ImportPreview>, ApiError> {
    crate::api::reject_demo_mutation(&state)?;
    preview_source(&state, &bytes, parse_sharesight).await
}

pub async fn sharesight_commit(
    State(state): State<AppState>,
    Query(params): Query<CommitParams>,
    ImportBody(bytes): ImportBody,
) -> Result<Json<ImportResult>, ApiError> {
    crate::api::reject_demo_mutation(&state)?;
    commit_source(&state, &bytes, "SHARESIGHT", &params, parse_sharesight).await
}

pub async fn avanza_preview(
    State(state): State<AppState>,
    Query(params): Query<PreviewParams>,
    ImportBody(bytes): ImportBody,
) -> Result<Json<ImportPreview>, ApiError> {
    crate::api::reject_demo_mutation(&state)?;
    avanza_preview_inner(&state, &bytes, params).await
}

pub async fn avanza_commit(
    State(state): State<AppState>,
    Query(params): Query<CommitParams>,
    ImportBody(bytes): ImportBody,
) -> Result<Json<ImportResult>, ApiError> {
    crate::api::reject_demo_mutation(&state)?;
    let is_replace = params.mode.as_deref() == Some("replace");
    if is_replace {
        let replace_batch_id = params.replace_batch_id.ok_or_else(|| {
            ApiError::bad_request(
                "missing_replace_batch_id",
                "mode=replace requires replace_batch_id".to_string(),
            )
        })?;
        avanza_commit_replace(&state, &bytes, replace_batch_id, &params)
            .await
            .inspect_err(|error| {
                let outcome = if error.status().is_client_error() {
                    "refused"
                } else {
                    "failed"
                };
                crate::engine_warn!(
                    "Avanza refresh batch={replace_batch_id} {outcome} code={}",
                    error.code()
                );
            })
    } else {
        commit_source(&state, &bytes, "AVANZA", &params, parse_avanza).await
    }
}

pub async fn rollback(
    State(state): State<AppState>,
    Path(batch_id): Path<i64>,
) -> Result<Json<RollbackResult>, ApiError> {
    crate::api::reject_demo_mutation(&state)?;

    if import_batches::find(&state.pool, batch_id).await?.is_none() {
        return Err(ApiError::not_found("import batch", batch_id));
    }

    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?;

    let affected = transactions::instrument_ids_for_batch(&mut tx, batch_id).await?;
    let removed = transactions::delete_batch_in_tx(&mut tx, batch_id).await?;

    for instrument_id in affected {
        let ledger = transactions::ledger_for_instrument_in_tx(&mut tx, instrument_id).await?;
        domain::derive_position(&ledger).map_err(ApiError::from)?;
    }

    let deleted = import_batches::delete_in_tx(&mut tx, batch_id).await?;
    if deleted == 0 {
        return Err(ApiError::not_found("import batch", batch_id));
    }

    tx.commit()
        .await
        .map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(Json(RollbackResult { batch_id, removed }))
}

fn parse_sharesight(bytes: &[u8]) -> Result<PreparedImport, ParseError> {
    parse_report(bytes).map(|report| sharesight_prepared(&report))
}

fn parse_avanza(bytes: &[u8]) -> Result<PreparedImport, ParseError> {
    parse_avanza_report(bytes).map(|report| avanza_prepared(&report))
}

async fn preview_source(
    state: &AppState,
    bytes: &[u8],
    parse: fn(&[u8]) -> Result<PreparedImport, ParseError>,
) -> Result<Json<ImportPreview>, ApiError> {
    let hash = raw_file_hash(bytes);
    let duplicate_of_batch_id = import_batches::find_by_hash(&state.pool, &hash)
        .await?
        .map(|batch| batch.id);

    let prepared = match parse(bytes) {
        Ok(prepared) => prepared,
        Err(error) => return Ok(Json(parse_error_preview(error, duplicate_of_batch_id))),
    };

    let ctx = load_plan_context(state).await?;
    let plan = build_plan(&prepared, &ctx);

    let closing = closing_convicted_append(state, &ctx, &plan.new_mapped_rows).await?;
    let mut preview = append_preview(&prepared, &plan, &closing);
    preview.duplicate_of_batch_id = duplicate_of_batch_id;
    Ok(Json(preview))
}

async fn avanza_preview_inner(
    state: &AppState,
    bytes: &[u8],
    params: PreviewParams,
) -> Result<Json<ImportPreview>, ApiError> {
    let hash = raw_file_hash(bytes);
    let duplicate_of_batch_id = import_batches::find_by_hash(&state.pool, &hash)
        .await?
        .map(|batch| batch.id);
    let replace_candidate_batch_id = import_batches::find_latest_by_source(&state.pool, "AVANZA")
        .await?
        .map(|batch| batch.id);
    let refresh_batch_id =
        replace_candidate_batch_id.filter(|_| params.mode != Some(PreviewMode::Append));
    let explicit_exclusion = params
        .exclude
        .as_deref()
        .map(|raw| parse_asset_key_set(Some(raw)));

    let prepared = match parse_avanza(bytes) {
        Ok(prepared) => prepared,
        Err(error) => {
            let mut preview = parse_error_preview(error, duplicate_of_batch_id);
            preview.excluded = explicit_exclusion.unwrap_or_default().into_iter().collect();
            if refresh_batch_id.is_some() {
                preview.mode = PreviewMode::Refresh;
                preview.refresh = Some(RefreshPreviewDto::default());
                preview.replace_candidate_batch_id = refresh_batch_id;
            }
            return Ok(Json(preview));
        }
    };

    let entries = import_ignore_list::list(&state.pool)
        .await
        .inspect_err(|error| {
            crate::engine_error!(
                "POST /api/import/avanza/preview could not load ignore list: {error}"
            );
        })?;
    let excluded =
        explicit_exclusion.unwrap_or_else(|| default_exclusion_with_ignored(&prepared, &entries));

    let (mut preview, ctx) = if let Some(batch_id) = refresh_batch_id {
        let mut tx = state
            .pool
            .begin()
            .await
            .map_err(|error| ApiError::internal(error.to_string()))?;
        let context = load_refresh_context_in_tx(&mut tx, batch_id).await?;
        let plan = build_refresh_plan(&prepared, &context.plan, &context.inputs, &excluded);
        let closing = context.closing_positions(&plan);
        (refresh_preview(&prepared, &plan, &closing), context.plan)
    } else {
        let ctx = load_plan_context(state).await?;
        let effective = exclude_assets(&prepared, &excluded);
        let plan = build_plan(&effective, &ctx);
        let closing = closing_convicted_append(state, &ctx, &plan.new_mapped_rows).await?;
        let mut preview = append_preview(&prepared, &plan, &closing);
        preview.excluded = excluded.iter().cloned().collect();
        if !excluded.is_empty() {
            preview.assets = append_assets_in_export_order(&prepared, &excluded, preview.assets);
        }
        (preview, ctx)
    };

    let ignored = ignored_view(&entries, &prepared, &ctx);
    apply_avanza_ignore_list(&mut preview, &prepared, &ctx, &excluded, ignored);
    preview.covered_period = prepared.header.covered_period.map(CoveredPeriodDto::from);
    preview.accounts = prepared.header.accounts.names.into_iter().collect();
    preview.duplicate_of_batch_id = duplicate_of_batch_id;
    preview.replace_candidate_batch_id = replace_candidate_batch_id;
    if let Some(id) = replace_candidate_batch_id {
        if import_batches::count_by_source(&state.pool, "AVANZA").await? > 1 {
            preview.replace_candidate_warning = Some(format!(
                "Multiple Avanza imports found; refreshing batch {id}, others are left untouched"
            ));
        }
    }
    Ok(Json(preview))
}

fn apply_avanza_ignore_list(
    preview: &mut ImportPreview,
    prepared: &PreparedImport,
    ctx: &PlanContext,
    excluded: &BTreeSet<String>,
    ignored: Vec<IgnoredSecurity>,
) {
    let ignored_keys: BTreeSet<_> = ignored
        .iter()
        .flat_map(|security| security.asset_keys.iter().cloned())
        .collect();
    let hidden_ignored_keys: BTreeSet<_> = ignored_keys.intersection(excluded).cloned().collect();

    for assets in [&mut preview.assets, &mut preview.already_imported_assets] {
        assets.retain(|asset| !hidden_ignored_keys.contains(&asset.asset_key));
        for asset in assets {
            asset.can_ignore = can_ignore(&asset.asset_key, ctx);
        }
    }
    preview.ignored = ignored.into_iter().map(Into::into).collect();

    let counts = retained_source_counts(prepared, excluded);
    preview.counts.rows = counts.rows;
    preview.counts.buys = counts.buys;
    preview.counts.sells = counts.sells;
    preview.counts.splits = counts.splits;
    preview.counts.dividends = counts.dividends;
    preview.counts.skipped = skipped_count(prepared, excluded);
}

fn append_assets_in_export_order(
    prepared: &PreparedImport,
    excluded: &BTreeSet<String>,
    selected: Vec<AssetGroupDto>,
) -> Vec<AssetGroupDto> {
    let mut selected: BTreeMap<_, _> = selected
        .into_iter()
        .map(|asset| (asset.asset_key.clone(), asset))
        .collect();
    build_plan(prepared, &PlanContext::default())
        .assets
        .into_iter()
        .filter_map(|asset| {
            if excluded.contains(&asset.asset_key) {
                Some(AssetGroupDto {
                    asset_key: asset.asset_key,
                    name: asset.name,
                    currency: asset.currency,
                    default_selected: asset.default_selected,
                    skipped_reason: asset.skipped_reason,
                    warnings: asset.warnings.iter().map(row_note_dto).collect(),
                    errors: asset.errors.iter().map(row_note_dto).collect(),
                    ..Default::default()
                })
            } else {
                selected.remove(&asset.asset_key)
            }
        })
        .collect()
}

fn append_preview(
    prepared: &PreparedImport,
    plan: &ImportPlan,
    closing: &[ClosingConvictedPosition],
) -> ImportPreview {
    ImportPreview {
        metadata: Some(preview_metadata(prepared)),
        counts: counts_dto(plan),
        assets: plan.assets.iter().map(asset_group_dto).collect(),
        already_imported_assets: plan
            .already_imported_assets
            .iter()
            .map(asset_group_dto)
            .collect(),
        new_instruments: plan
            .new_instruments
            .iter()
            .map(new_instrument_dto)
            .collect(),
        warnings: plan.warnings.iter().map(row_note_dto).collect(),
        errors: plan.errors.iter().map(row_note_dto).collect(),
        conviction_close_positions: closing
            .iter()
            .map(ConvictionClosePositionDto::from_position)
            .collect(),
        ..Default::default()
    }
}

fn refresh_preview(
    prepared: &PreparedImport,
    plan: &RefreshPlan,
    closing: &[ClosingConvictedPosition],
) -> ImportPreview {
    let new_instruments = plan.changes.as_ref().map_or_else(
        |_| Vec::new(),
        |diff| {
            let mut seen = BTreeSet::new();
            diff.inserts
                .iter()
                .filter(|insert| {
                    insert.instrument_id.is_none()
                        && insert.row.proposed.kind != TransactionKind::Split
                        && seen.insert(&insert.asset_key)
                })
                .map(|insert| new_instrument_dto(&insert.row.instrument))
                .collect()
        },
    );
    ImportPreview {
        mode: PreviewMode::Refresh,
        metadata: Some(preview_metadata(prepared)),
        counts: PreviewCounts {
            new_instruments: new_instruments.len(),
            warnings: plan.warnings.len(),
            errors: plan.errors.len(),
            ..Default::default()
        },
        assets: plan.assets.iter().map(refresh_asset_group_dto).collect(),
        already_imported_assets: plan
            .already_imported_assets
            .iter()
            .map(refresh_asset_group_dto)
            .collect(),
        new_instruments,
        warnings: plan.warnings.iter().map(row_note_dto).collect(),
        errors: plan.errors.iter().map(row_note_dto).collect(),
        excluded: plan.excluded().iter().cloned().collect(),
        refresh: Some(RefreshPreviewDto::from_plan(plan)),
        conviction_close_positions: closing
            .iter()
            .map(ConvictionClosePositionDto::from_position)
            .collect(),
        ..Default::default()
    }
}

fn preview_metadata(prepared: &PreparedImport) -> PreviewMetadata {
    PreviewMetadata {
        title: prepared.header.title.clone(),
        date_from: prepared.header.date_from.to_string(),
        date_to: prepared.header.date_to.to_string(),
    }
}

fn skipped_count(prepared: &PreparedImport, excluded: &BTreeSet<String>) -> usize {
    prepared
        .outcomes
        .iter()
        .filter(|outcome| match outcome {
            RowOutcome::Skip { asset_key, .. } | RowOutcome::Excluded { asset_key, .. } => {
                asset_key.as_ref().is_none_or(|key| !excluded.contains(key))
            }
            _ => false,
        })
        .count()
}

async fn avanza_commit_replace(
    state: &AppState,
    bytes: &[u8],
    batch_id: i64,
    params: &CommitParams,
) -> Result<Json<ImportResult>, ApiError> {
    let prepared =
        parse_avanza(bytes).map_err(|error| ApiError::bad_request(error.code, error.message))?;
    if let Some(refusal) = refresh_refusal(&ExportScope::from_prepared(&prepared)) {
        return Err(refresh_refusal_error(refusal));
    }

    let excluded = parse_asset_key_set(params.exclude.as_deref());
    let conviction = conviction_choices(params);
    let applied = refresh_batch(
        state,
        RefreshRequest {
            batch_id,
            hash: &raw_file_hash(bytes),
            prepared: &prepared,
            excluded: &excluded,
            confirm_changes: params
                .confirm_changes
                .as_deref()
                .filter(|token| !token.is_empty()),
            conviction: &conviction,
        },
    )
    .await?;

    let mut counts = PreviewCounts {
        rows: applied.inserts.len(),
        skipped: skipped_count(&prepared, &BTreeSet::new()),
        ..Default::default()
    };
    let mut new_instruments = BTreeSet::new();
    for insert in &applied.inserts {
        match insert.row.proposed.kind {
            TransactionKind::Buy => counts.buys += 1,
            TransactionKind::Sell => counts.sells += 1,
            TransactionKind::Split => counts.splits += 1,
            TransactionKind::Dividend => counts.dividends += 1,
        }
        if insert.instrument_id.is_none() {
            new_instruments.insert(&insert.asset_key);
        }
    }
    counts.new_instruments = new_instruments.len();

    let mut warnings = unknown_exclusion_warnings(&prepared, &excluded);
    warnings.extend(applied.warnings.iter().map(row_note_dto));
    counts.warnings = warnings.len();
    Ok(Json(ImportResult {
        batch_id,
        rollback_available: false,
        removed: applied.removed,
        redated: applied.redated,
        filled: applied.filled,
        counts,
        warnings,
    }))
}

// Invariant: already-imported rows (fingerprint-matched by build_plan) are
// excluded from new_mapped_rows and therefore never written to write_batch.
async fn commit_source(
    state: &AppState,
    bytes: &[u8],
    source: &str,
    params: &CommitParams,
    parse: fn(&[u8]) -> Result<PreparedImport, ParseError>,
) -> Result<Json<ImportResult>, ApiError> {
    let hash = raw_file_hash(bytes);
    let prepared =
        parse(bytes).map_err(|error| ApiError::bad_request(error.code, error.message))?;
    let exclude = parse_asset_key_set(params.exclude.as_deref());

    let effective = exclude_assets(&prepared, &exclude);
    let ctx = load_plan_context(state).await?;
    let plan = build_plan(&effective, &ctx);
    reject_on_errors(&plan.errors)?;

    let duplicate = import_batches::find_by_hash(&state.pool, &hash).await?;
    if let Some(existing) = &duplicate {
        if !params.allow_duplicate {
            return Err(duplicate_conflict(existing.id));
        }
    }

    if plan.new_mapped_rows.is_empty() && !(params.allow_duplicate && duplicate.is_some()) {
        return Err(ApiError::bad_request(
            "nothing_to_import",
            "No new rows to import for the selected securities.",
        ));
    }

    let closing = closing_convicted_append(state, &ctx, &plan.new_mapped_rows).await?;
    let conviction_to_other_ids =
        resolve_conviction_choices(&closing, &conviction_choices(params))?;

    // Use the already-filtered list from the plan so already-imported
    // rows are not written again on append.
    let batch_id = write_batch(
        state,
        source,
        &hash,
        &plan.new_mapped_rows,
        &conviction_to_other_ids,
    )
    .await?;

    Ok(Json(ImportResult {
        batch_id,
        rollback_available: true,
        removed: 0,
        redated: 0,
        filled: 0,
        counts: effective_counts(&plan, &plan.new_mapped_rows),
        warnings: unknown_exclusion_warnings(&prepared, &exclude),
    }))
}

fn unknown_exclusion_warnings(
    prepared: &PreparedImport,
    excluded: &BTreeSet<String>,
) -> Vec<RowNoteDto> {
    let known = known_asset_keys(prepared);
    excluded
        .difference(&known)
        .map(|key| RowNoteDto {
            row: None,
            code: "unknown_exclude_key",
            message: format!("exclude key {key:?} matched no asset"),
        })
        .collect()
}

fn parse_error_preview(error: ParseError, duplicate_of_batch_id: Option<i64>) -> ImportPreview {
    ImportPreview {
        metadata: None,
        counts: PreviewCounts {
            errors: 1,
            ..Default::default()
        },
        assets: Vec::new(),
        already_imported_assets: Vec::new(),
        new_instruments: Vec::new(),
        warnings: Vec::new(),
        errors: vec![RowNoteDto {
            row: error.row,
            code: error.code,
            message: error.message,
        }],
        duplicate_of_batch_id,
        ..Default::default()
    }
}

pub(crate) async fn load_plan_context(state: &AppState) -> Result<PlanContext, ApiError> {
    let instrument_rows = instruments::list(&state.pool).await?;
    let mut existing_ledgers = BTreeMap::new();
    let mut existing_instruments = Vec::new();

    for row in &instrument_rows {
        existing_instruments.push(ExistingInstrument {
            id: row.id,
            exchange: row.exchange.clone(),
            symbol: row.symbol.clone(),
            currency: row.currency.clone(),
            isin: row.isin.clone(),
        });
        existing_ledgers.insert(
            row.id,
            transactions::ledger_for_instrument(&state.pool, row.id).await?,
        );
    }

    Ok(PlanContext {
        existing_instruments,
        existing_ledgers,
        max_existing_id: transactions::max_id(&state.pool).await?,
    })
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

fn counts_dto(plan: &ImportPlan) -> PreviewCounts {
    PreviewCounts {
        rows: plan.counts.rows,
        buys: plan.counts.buys,
        sells: plan.counts.sells,
        splits: plan.counts.splits,
        dividends: plan.counts.dividends,
        new_instruments: plan.counts.new_instruments,
        skipped: plan.counts.skipped,
        warnings: plan.counts.warnings,
        errors: plan.counts.errors,
    }
}

fn effective_counts(plan: &ImportPlan, mapped: &[MappedRow]) -> PreviewCounts {
    let mut counts = counts_dto(plan);
    counts.rows = mapped.len();
    counts.buys = kind_count(mapped, domain::TransactionKind::Buy);
    counts.sells = kind_count(mapped, domain::TransactionKind::Sell);
    counts.splits = kind_count(mapped, domain::TransactionKind::Split);
    counts.dividends = kind_count(mapped, domain::TransactionKind::Dividend);
    counts
}

fn kind_count(mapped: &[MappedRow], kind: domain::TransactionKind) -> usize {
    mapped
        .iter()
        .filter(|row| row.proposed.kind == kind)
        .count()
}

fn asset_group_dto(group: &AssetGroup) -> AssetGroupDto {
    AssetGroupDto {
        asset_key: group.asset_key.clone(),
        name: group.name.clone(),
        currency: group.currency.clone(),
        buys: group.buys,
        sells: group.sells,
        splits: group.splits,
        dividends: group.dividends,
        already_imported_buys: group.already_imported_buys,
        already_imported_sells: group.already_imported_sells,
        already_imported_splits: group.already_imported_splits,
        already_imported_dividends: group.already_imported_dividends,
        default_selected: group.default_selected,
        skipped_reason: group.skipped_reason.clone(),
        warnings: group.warnings.iter().map(row_note_dto).collect(),
        errors: group.errors.iter().map(row_note_dto).collect(),
        is_new_instrument: group.is_new_instrument,
        has_proposed_change: group.buys + group.sells + group.splits + group.dividends > 0,
        ..Default::default()
    }
}

fn refresh_asset_group_dto(group: &RefreshAssetGroup) -> AssetGroupDto {
    AssetGroupDto {
        will_remove: group.counts.will_remove,
        redated: group.counts.redated,
        filled: group.counts.filled,
        kept_out_of_period: group.counts.kept_out_of_period,
        has_proposed_change: group.has_proposed_change,
        ..asset_group_dto(&group.asset)
    }
}

fn new_instrument_dto(key: &InstrumentKey) -> NewInstrumentDto {
    NewInstrumentDto {
        exchange: key.exchange.clone(),
        symbol: key.symbol.clone(),
        name: key.name.clone(),
        currency: key.currency.clone(),
        isin: key.isin.clone(),
    }
}

fn row_note_dto(note: &RowNote) -> RowNoteDto {
    RowNoteDto {
        row: note.row,
        code: note.code,
        message: note.message.clone(),
    }
}

/// Signed quantity a mapped row contributes to a position (0 for dividends).
///
/// An invalid row counts as 0: at commit `reject_on_errors` runs first, so only
/// valid rows reach here; in preview an already-erroring row cannot be committed
/// anyway, so treating it as a non-contributor is the safe approximation.
fn mapped_row_quantity(row: &MappedRow) -> i64 {
    if row.proposed.kind == TransactionKind::Dividend {
        return 0;
    }
    domain::validate(&row.proposed).unwrap_or(0)
}

/// Detect existing convicted open positions the pending append would close.
async fn closing_convicted_append(
    state: &AppState,
    ctx: &PlanContext,
    new_rows: &[MappedRow],
) -> Result<Vec<ClosingConvictedPosition>, ApiError> {
    let conviction_by_id: BTreeMap<i64, ConvictionLevel> = instruments::list(&state.pool)
        .await?
        .iter()
        .filter_map(|row| ConvictionLevel::from_db_str(&row.conviction).map(|c| (row.id, c)))
        .collect();

    let mut guard_instruments = Vec::new();
    for existing in &ctx.existing_instruments {
        let ledger = ctx.existing_ledgers.get(&existing.id);
        let current_quantity = ledger.map(|l| net_quantity(l)).unwrap_or(0);

        let new_contribution: i64 = new_rows
            .iter()
            .filter(|row| existing.matches(&row.instrument))
            .map(mapped_row_quantity)
            .sum();

        guard_instruments.push(GuardInstrument {
            instrument_id: existing.id,
            asset_key: existing.asset_key(),
            symbol: existing.symbol.clone(),
            conviction: conviction_by_id
                .get(&existing.id)
                .copied()
                .unwrap_or(ConvictionLevel::Other),
            current_quantity,
            predicted_quantity: predicted_quantity_append(current_quantity, new_contribution),
        });
    }

    Ok(closing_convicted_positions(&guard_instruments))
}

fn conviction_choices(params: &CommitParams) -> ConvictionChoices {
    ConvictionChoices {
        keep: parse_asset_key_set(params.conviction_keep.as_deref()),
        to_other: parse_asset_key_set(params.conviction_to_other.as_deref()),
    }
}

#[cfg(test)]
mod tests {
    use super::{effective_counts, AssetGroup, ImportPlan};
    use crate::domain::{ProposedTransaction, TransactionKind};
    use crate::import::core::outcome::InstrumentKey;
    use crate::import::core::outcome::MappedRow;
    use crate::import::core::plan::PlanCounts;
    use chrono::NaiveDate;
    use rust_decimal_macros::dec;

    fn dummy_instrument() -> InstrumentKey {
        InstrumentKey {
            exchange: "AVANZA".to_string(),
            symbol: "TEST".to_string(),
            name: "Test".to_string(),
            currency: "SEK".to_string(),
            isin: Some("SE0000000001".to_string()),
        }
    }

    fn dividend_row() -> MappedRow {
        MappedRow {
            source_row_number: 1,
            instrument: dummy_instrument(),
            proposed: ProposedTransaction {
                kind: TransactionKind::Dividend,
                trade_date: NaiveDate::from_ymd_opt(2026, 5, 20).unwrap(),
                quantity: 5,
                price: None,
                dividend_per_share: Some(dec!(7.5)),
                currency: Some("SEK".to_string()),
                fx_rate_to_base: Some(dec!(1)),
                brokerage_base: None,
            },
            source_value: Some(dec!(37.5)),
            source_currency: Some("SEK".to_string()),
            note: None,
            fx_warning: false,
        }
    }

    #[test]
    fn effective_counts_dividends_come_from_mapped_rows() {
        let plan = ImportPlan {
            counts: PlanCounts {
                rows: 2,
                dividends: 2,
                ..Default::default()
            },
            new_instruments: Vec::new(),
            assets: vec![AssetGroup {
                asset_key: "retained".to_string(),
                name: "Retained".to_string(),
                currency: "SEK".to_string(),
                buys: 0,
                sells: 0,
                splits: 0,
                dividends: 1,
                already_imported_buys: 0,
                already_imported_sells: 0,
                already_imported_splits: 0,
                already_imported_dividends: 0,
                default_selected: true,
                skipped_reason: None,
                warnings: Vec::new(),
                errors: Vec::new(),
                is_new_instrument: false,
            }],
            already_imported_assets: Vec::new(),
            new_mapped_rows: Vec::new(),
            warnings: Vec::new(),
            errors: Vec::new(),
        };

        // No dividend in mapped rows → count is 0
        let counts_no_dividend = effective_counts(&plan, &[]);
        assert_eq!(counts_no_dividend.rows, 0);
        assert_eq!(counts_no_dividend.dividends, 0);

        // Dividend in mapped rows → count is 1
        let mapped = vec![dividend_row()];
        let counts_with_dividend = effective_counts(&plan, &mapped);
        assert_eq!(counts_with_dividend.rows, 1);
        assert_eq!(counts_with_dividend.dividends, 1);
    }
}
