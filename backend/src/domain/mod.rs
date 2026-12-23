//! Pure ledger domain: transaction kinds, validation, and position derivation.
//! Contains no axum, sqlx, HTTP, or provider types and performs no I/O.

#![allow(dead_code)]

mod attribution;
mod availability;
pub(crate) mod calendar;
mod cash_flow;
mod conviction;
pub(crate) mod currency;
mod day_change;
mod holding_period_return;
pub mod market_index;
mod market_snapshot;
mod money_weighted_return;
pub mod opportunity_evidence;
mod performance;
mod period_amounts;
mod position;
mod price_history;
mod price_resolution;
mod price_scale;
mod rebalance;
mod recent_price_change;
mod running_average_cost;
mod split_restatement;
mod transaction;
mod valuation;
mod valuation_summary;
mod value_history;

#[allow(unused_imports)]
pub use conviction::{
    derive_targets, gap_band_status, pool_membership, ConvictionLevel, ConvictionTargetInput,
    ConvictionTargetOutput, MarketValueState, TargetField, TargetReason, TargetStatus,
};

pub use cash_flow::{period_cash_flows, CashFlow};
pub use money_weighted_return::{compute_money_weighted_return, MoneyWeightedReturn};
#[allow(unused_imports)]
pub use performance::{
    apply_annualisation, compute_modified_dietz, compute_modified_dietz_denominator,
    compute_period_amounts, reconstruct_period, DisplayPercentKind, PeriodAmounts, PeriodLedger,
};
pub(crate) use period_amounts::{one_day_source_mismatch, period_income};
#[allow(unused_imports)]
pub use position::{
    derive_position, derive_position_performance, BaseAmount, BaseCostBasis, Position,
    PositionPerformance, RealizedGain, UnavailableReason,
};
pub use price_resolution::{
    pick_latest_on_or_before, pick_previous_before, resolve_price_series, ProviderCode,
};
pub(crate) use price_resolution::{pick_latest_on_or_before_by_date, resolve_series_by_date};
pub use price_scale::ValuationPrice;
pub(crate) use price_scale::{closes_agree, split_steps, SplitStep};
#[allow(unused_imports)]
pub use rebalance::{
    build_ladder, CandidateBalance, PlannedTrade, RankBy, RebalanceCandidate, RebalanceLadder,
    RebalanceRung, RebalanceUnavailable, TradeSide, UntradedCandidate, UntradedReason,
};
#[allow(unused_imports)]
pub use recent_price_change::{
    price_versus_average, recent_price_change, PriceVersusAverage, PriceVersusAverageReason,
    RecentChangeReason, RecentPriceChange, RecentWindow, RECENT_CHANGE_HISTORY_DAYS,
    START_CLOSE_MAX_AGE_TRADING_DAYS,
};
#[allow(unused_imports)]
pub use running_average_cost::{
    running_average_cost, AverageCostSegment, AverageCostStep, RunningAverageCost,
};
#[allow(unused_imports)]
pub use transaction::{
    validate, LedgerError, LedgerTransaction, ProposedTransaction, TransactionKind, ValidationError,
};
pub(crate) use valuation::value_position_with_scale;
#[allow(unused_imports)]
pub use valuation::{
    build_price_history, summarize_holdings, value_position, Availability, DataFreshness,
    FxApplied, FxCandidate, FxSnapshot, PriceCandidate, PricePoint, PriceSnapshot, ValuationReason,
    ValuationSummary, ValuedHolding,
};
pub use value_history::{build_value_history, ValueHistoryInstrument, ValueHistoryPoint};
pub mod company_figures;
pub mod fundamentals;
pub(crate) use market_snapshot::{data_freshness, trading_days_stale};
pub mod report_dates;
