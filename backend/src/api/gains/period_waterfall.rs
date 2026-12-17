use super::performance::PerformanceAccumulator;
use super::types::PeriodWaterfallResponse;

impl PeriodWaterfallResponse {
    pub(super) fn from_performance(performance: &PerformanceAccumulator) -> Self {
        Self {
            start_value_base: performance.amount_response(performance.begin_mv),
            bought_base: performance.amount_response(performance.bought),
            price_effect_base: performance.amount_response(performance.price_effect),
            fx_effect_base: performance.amount_response(performance.currency_gain),
            income_base: performance.amount_response(performance.income_gain),
            brokerage_base: performance.amount_response(performance.brokerage),
            taken_out_base: performance.amount_response(performance.sold + performance.income_gain),
            end_value_base: performance.amount_response(performance.end_mv),
            total_return_base: performance.amount_response(performance.total_return),
            excluded_rows: performance.excluded_rows,
        }
    }
}
