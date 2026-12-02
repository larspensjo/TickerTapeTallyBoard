use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;

use crate::import::core::covered_period::CoveredPeriod;
use crate::import::core::refresh_diff::{KeepReason, RemovalLabel, RemovalReason};
use crate::import::core::refresh_plan::RefreshPlan;

#[derive(Debug, Serialize)]
pub struct CoveredPeriodDto {
    from: NaiveDate,
    to: NaiveDate,
}

impl From<CoveredPeriod> for CoveredPeriodDto {
    fn from(period: CoveredPeriod) -> Self {
        Self {
            from: period.first,
            to: period.last,
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct RefreshPreviewDto {
    refusal: Option<RefreshRefusalDto>,
    redated: Vec<RedatedTradeDto>,
    removals: Vec<RemovalDto>,
    fills: Vec<FillDto>,
    removal_count: usize,
    requires_removal_tick: bool,
    change_token: Option<String>,
    kept_out_of_period: usize,
    kept_untouched_instruments: usize,
    kept_absent_kinds: Vec<AbsentKindDto>,
}

#[derive(Debug, Serialize)]
struct RefreshRefusalDto {
    code: &'static str,
    message: &'static str,
}

#[derive(Debug, Serialize)]
struct RedatedTradeDto {
    asset_key: String,
    name: String,
    kind: &'static str,
    quantity: i64,
    old_date: NaiveDate,
    new_date: NaiveDate,
}

#[derive(Debug, Serialize)]
struct RemovalDto {
    asset_key: String,
    name: String,
    kind: &'static str,
    trade_date: NaiveDate,
    quantity: i64,
    labels: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
struct FillDto {
    asset_key: String,
    name: String,
    kind: &'static str,
    trade_date: NaiveDate,
    quantity: i64,
    fx_rate_to_base: Decimal,
    source_value: Option<Decimal>,
    source_currency: Option<String>,
    brokerage: Option<Decimal>,
    brokerage_currency: Option<String>,
}

#[derive(Debug, Serialize)]
struct AbsentKindDto {
    kind: &'static str,
    count: usize,
}

impl RefreshPreviewDto {
    pub(super) fn from_plan(plan: &RefreshPlan) -> Self {
        let diff = match &plan.changes {
            Ok(diff) => diff,
            Err(refusal) => {
                return Self {
                    refusal: Some(RefreshRefusalDto {
                        code: refusal.code(),
                        message: refusal.message(),
                    }),
                    ..Default::default()
                };
            }
        };
        let names: BTreeMap<_, _> = plan
            .assets
            .iter()
            .map(|group| (group.asset.asset_key.as_str(), group.asset.name.as_str()))
            .collect();
        let name = |key: &str| names.get(key).copied().unwrap_or(key).to_string();
        let mut preview = Self {
            requires_removal_tick: diff.requires_removal_tick(),
            change_token: diff.change_token(),
            kept_out_of_period: diff
                .kept_counts
                .get(&KeepReason::OutOfPeriod)
                .copied()
                .unwrap_or(0),
            kept_untouched_instruments: diff
                .kept
                .iter()
                .filter(|row| {
                    matches!(row.reason, KeepReason::Deselected | KeepReason::Unmentioned)
                })
                .map(|row| row.asset_key.as_str())
                .collect::<BTreeSet<_>>()
                .len(),
            kept_absent_kinds: diff
                .kept_absent_kinds
                .iter()
                .map(|kept| AbsentKindDto {
                    kind: kept.kind.as_db_str(),
                    count: kept.count,
                })
                .collect(),
            ..Default::default()
        };
        for removal in &diff.removals {
            let row = &removal.row.0.ledger;
            let asset_key = removal.asset_key.clone();
            match removal.reason {
                RemovalReason::Redated { new_date, .. } => preview.redated.push(RedatedTradeDto {
                    name: name(&asset_key),
                    asset_key,
                    kind: row.kind.as_db_str(),
                    quantity: row.quantity,
                    old_date: row.trade_date,
                    new_date,
                }),
                RemovalReason::NotInExport => preview.removals.push(RemovalDto {
                    name: name(&asset_key),
                    asset_key,
                    kind: row.kind.as_db_str(),
                    trade_date: row.trade_date,
                    quantity: row.quantity,
                    labels: removal.labels.iter().copied().map(removal_label).collect(),
                }),
            }
        }
        preview.removal_count = preview.removals.len();
        preview.fills = diff
            .fills
            .iter()
            .map(|fill| {
                let row = &fill.row.0.ledger;
                FillDto {
                    asset_key: fill.asset_key.clone(),
                    name: name(&fill.asset_key),
                    kind: row.kind.as_db_str(),
                    trade_date: row.trade_date,
                    quantity: row.quantity,
                    fx_rate_to_base: fill.fx_rate_to_base,
                    source_value: fill.source_value,
                    source_currency: fill.source_currency.clone(),
                    brokerage: fill.brokerage,
                    brokerage_currency: fill.brokerage_currency.clone(),
                }
            })
            .collect();
        preview
    }
}

fn removal_label(label: RemovalLabel) -> &'static str {
    match label {
        RemovalLabel::PossiblyRedated => "possibly re-dated",
        RemovalLabel::LikelyEarlierRedateTwin => "likely left by an earlier re-date",
        RemovalLabel::DividendRestatedByAvanza => "dividend re-stated by Avanza",
    }
}
