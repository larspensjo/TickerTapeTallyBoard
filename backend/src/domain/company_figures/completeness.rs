//! Which groups of inputs a provider answer lacks for its latest quarter.
use super::{quarter_grid, unit_check, ReportedValue};
use crate::domain::fundamentals::{FundamentalValue, Metric, PeriodType};
use chrono::NaiveDate;

/// A group is missing only when no usable alternative was sent. Figures that are
/// present but unusable, such as negative equity, are not missing, and neither is
/// one absent series whose substitute arrived.
pub fn missing_inputs(answer: &[FundamentalValue], today: NaiveDate) -> Vec<&'static str> {
    let values: Vec<_> = answer
        .iter()
        .map(|input| ReportedValue {
            // Whether a figure was sent does not depend on the currencies agreeing.
            input: FundamentalValue {
                currency: None,
                ..input.clone()
            },
            fetched_on: today,
        })
        .collect();
    let grid = quarter_grid(&values, &[]);
    let Some(latest) = grid.last() else {
        return vec![];
    };
    let has = |metric: Metric, period: PeriodType, date: NaiveDate| {
        answer
            .iter()
            .any(|v| v.metric == metric && v.period_type == period && v.period_end == date)
    };
    let quarter = |metric| has(metric, PeriodType::Quarter, latest.period_end);
    let previous = unit_check::previous_quarter(answer, latest.period_end);
    let unit_evidence = unit_check::recent_market_value(answer.iter(), today).is_some()
        || (has(Metric::PriceToBook, PeriodType::Evidence, latest.period_end)
            && quarter(Metric::OrdinaryShares)
            && previous.is_none_or(|end| {
                has(Metric::CommonEquity, PeriodType::Evidence, end)
                    && has(Metric::OrdinaryShares, PeriodType::Quarter, end)
            }));
    [
        (
            "revenue",
            latest.sales.value.is_some() || latest.substitute.sales.value.is_some(),
        ),
        ("net_income", latest.net_income.value.is_some()),
        (
            "share_count",
            quarter(Metric::DilutedShares) || quarter(Metric::OrdinaryShares),
        ),
        ("share_unit", unit_evidence),
    ]
    .into_iter()
    .filter_map(|(group, present)| (!present).then_some(group))
    .collect()
}
