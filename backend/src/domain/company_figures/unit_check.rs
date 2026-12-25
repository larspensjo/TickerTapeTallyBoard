//! Evidence for how many reported shares one listing unit represents.
use crate::domain::fundamentals::{FundamentalValue, Metric, PeriodType};
use chrono::NaiveDate;

const MARKET_VALUE_MAX_AGE_DAYS: i64 = 30;

/// The newest market value, when it is recent enough to be evidence.
pub fn recent_market_value<'a>(
    values: impl Iterator<Item = &'a FundamentalValue>,
    today: NaiveDate,
) -> Option<&'a FundamentalValue> {
    values
        .filter(|v| v.metric == Metric::MarketCap)
        .max_by_key(|v| v.period_end)
        .filter(|v| (0..=MARKET_VALUE_MAX_AGE_DAYS).contains(&(today - v.period_end).num_days()))
}

/// The reported quarter directly before `end`, if one is present.
pub(super) fn previous_quarter(values: &[FundamentalValue], end: NaiveDate) -> Option<NaiveDate> {
    values
        .iter()
        .filter(|v| v.period_type == PeriodType::Quarter)
        .map(|v| v.period_end)
        .filter(|candidate| is_previous_quarter(*candidate, end))
        .max()
}

pub(super) fn is_previous_quarter(candidate: NaiveDate, end: NaiveDate) -> bool {
    (80..=100).contains(&(end - candidate).num_days())
}

/// The quarter end whose close and rates the price-to-book check needs. None when a
/// recent market value decides instead, or when the latest quarter has no evidence.
pub fn book_check_quarter<'a>(
    values: impl Iterator<Item = &'a FundamentalValue> + Clone,
    today: NaiveDate,
) -> Option<NaiveDate> {
    if recent_market_value(values.clone(), today).is_some() {
        return None;
    }
    let latest = values
        .clone()
        .filter(|v| v.period_type == PeriodType::Quarter)
        .map(|v| v.period_end)
        .max()?;
    values
        .clone()
        .any(|v| v.metric == Metric::PriceToBook && v.period_end == latest)
        .then_some(latest)
}
