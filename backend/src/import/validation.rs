use std::collections::BTreeSet;

use axum::http::StatusCode;

use crate::api::ApiError;

use super::core::conviction_guard::{closing_asset_keys, ClosingConvictedPosition};
use super::core::outcome::RowNote;

pub(crate) struct ConvictionChoices {
    pub keep: BTreeSet<String>,
    pub to_other: BTreeSet<String>,
}

pub(crate) fn parse_asset_key_set(raw: Option<&str>) -> BTreeSet<String> {
    raw.unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn reject_on_errors(errors: &[RowNote]) -> Result<(), ApiError> {
    if errors.is_empty() {
        return Ok(());
    }

    let first = &errors[0];
    Err(ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        first.code,
        first.message.clone(),
    )
    .with_details(serde_json::json!({
        "errors": errors
            .iter()
            .map(|error| serde_json::json!({
                "row": error.row,
                "code": error.code,
                "message": error.message,
            }))
            .collect::<Vec<_>>()
    })))
}

/// Validate the user's keep/clear choices against the closing set and return the
/// instrument ids whose conviction should be cleared to `Other` at commit.
///
/// Every closing asset key must be covered by exactly one of keep/clear; an
/// uncovered key, or a key marked both, rejects the commit. Extra keys that no
/// longer close a position (e.g. after a re-preview) are ignored.
pub(crate) fn resolve_conviction_choices(
    closing: &[ClosingConvictedPosition],
    choices: &ConvictionChoices,
) -> Result<BTreeSet<i64>, ApiError> {
    if closing.is_empty() {
        return Ok(BTreeSet::new());
    }

    // Only choices for the currently-closing set matter; keys that no longer
    // close a position (e.g. after a re-preview) are ignored, including for the
    // conflict check, so a stale key cannot spuriously reject the commit.
    let required: BTreeSet<String> = closing_asset_keys(closing);
    let keep: BTreeSet<String> = choices.keep.intersection(&required).cloned().collect();
    let to_other: BTreeSet<String> = choices.to_other.intersection(&required).cloned().collect();

    let conflicting: Vec<String> = keep.intersection(&to_other).cloned().collect();
    if !conflicting.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "conviction_choice_conflict",
            "an asset key was marked both keep and change-to-other".to_string(),
        )
        .with_details(serde_json::json!({ "asset_keys": conflicting })));
    }

    let covered: BTreeSet<String> = keep.union(&to_other).cloned().collect();
    let missing: Vec<serde_json::Value> = closing
        .iter()
        .filter(|position| !covered.contains(&position.asset_key))
        .map(|position| {
            serde_json::json!({
                "instrument_id": position.instrument_id,
                "asset_key": position.asset_key,
                "symbol": position.symbol,
            })
        })
        .collect();
    if !missing.is_empty() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "conviction_choice_required",
            "closing convicted positions require a keep or change-to-other choice".to_string(),
        )
        .with_details(serde_json::json!({ "closing_positions": missing })));
    }

    Ok(closing
        .iter()
        .filter(|position| to_other.contains(&position.asset_key))
        .map(|position| position.instrument_id)
        .collect())
}
