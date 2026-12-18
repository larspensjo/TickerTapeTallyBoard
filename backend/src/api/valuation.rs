use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;
use sqlx::sqlite::SqlitePool;

use crate::api::error::ApiError;
use crate::db::{fx_rates, instruments};
use crate::domain::{
    currency::subunit_of, Availability, DataFreshness, FxCandidate, PriceCandidate, SplitStep,
    ValuationPrice, ValuationReason,
};
use crate::market_data::effective_prices::{self, PriceSourceMapping};
use crate::providers::BASE_FX_PROVIDER;

pub(super) const BASE_CURRENCY: &str = "SEK";

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum AvailabilityResponse {
    Available { value: String },
    Unavailable { reasons: Vec<String> },
}

#[derive(Debug, Serialize)]
pub(crate) struct PriceSnapshotResponse {
    pub date: String,
    pub close: String,
    pub currency: String,
    pub source: String,
    pub freshness: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct FxSnapshotResponse {
    pub date: String,
    pub rate: String,
    pub base: String,
    pub quote: String,
    pub freshness: String,
}

pub(super) struct ValuationInputs {
    pub latest_price: Option<PriceCandidate>,
    pub latest_fx: Option<FxCandidate>,
}

// Fundamentals consumes the stored close and applies its own split policy.
pub(super) async fn load_valuation_inputs(
    pool: &SqlitePool,
    instrument: &instruments::InstrumentRow,
    valuation_date: NaiveDate,
) -> Result<ValuationInputs, ApiError> {
    let inputs = load_position_inputs(pool, instrument, valuation_date, &[], true).await?;
    Ok(ValuationInputs {
        latest_price: inputs.latest_price.map(|price| price.candidate),
        latest_fx: inputs.latest_fx,
    })
}

pub(super) struct PositionInputs {
    pub has_price_coverage: bool,
    pub has_subunit_mapping: bool,
    pub latest_price: Option<ValuationPrice>,
    pub previous_price: Option<ValuationPrice>,
    pub latest_fx: Option<FxCandidate>,
    pub previous_fx: Option<FxCandidate>,
}

impl PositionInputs {
    pub(super) fn value(
        self,
        position: &crate::domain::Position,
        currency: &str,
        date: NaiveDate,
        steps: &[SplitStep],
        missing_price_reason: ValuationReason,
    ) -> (crate::domain::ValuedHolding, Option<Decimal>) {
        let latest_scale = self
            .latest_price
            .as_ref()
            .and_then(|price| price.scale(steps, date));
        let previous_scale = self
            .previous_price
            .as_ref()
            .and_then(|price| price.scale(steps, date));
        let price_per_share = self
            .latest_price
            .as_ref()
            .zip(latest_scale)
            .map(|(price, scale)| price.candidate.close * scale);
        let valuation = crate::domain::value_position_with_scale(
            position,
            currency,
            date,
            self.latest_price
                .map(|price| (price.candidate, latest_scale))
                .ok_or(missing_price_reason),
            (
                self.previous_price.map(|price| price.candidate),
                previous_scale,
            ),
            self.latest_fx,
            self.previous_fx,
        );
        (valuation, price_per_share)
    }
}

pub(super) async fn load_position_inputs(
    pool: &SqlitePool,
    instrument: &instruments::InstrumentRow,
    valuation_date: NaiveDate,
    steps: &[SplitStep],
    include_previous: bool,
) -> Result<PositionInputs, ApiError> {
    let sources = effective_prices::enabled_price_sources(pool, instrument.id).await?;
    let has_price_coverage = !sources.is_empty();
    let has_subunit_mapping = sources.iter().any(PriceSourceMapping::has_subunit_currency);
    let latest_price = if has_price_coverage && subunit_of(&instrument.currency).is_none() {
        effective_prices::valuation_on_or_before(pool, instrument.id, valuation_date)
            .await?
            .map(|close| close.into_price(steps))
    } else {
        None
    };
    let previous_price = if let Some(latest) = latest_price.as_ref().filter(|_| include_previous) {
        effective_prices::valuation_before(pool, instrument.id, latest.candidate.date)
            .await?
            .map(|close| close.into_price(steps))
    } else {
        None
    };

    let (latest_fx, previous_fx) = if instrument.currency.eq_ignore_ascii_case(BASE_CURRENCY) {
        (None, None)
    } else {
        let latest = fx_rates::find_latest_on_or_before(
            pool,
            &instrument.currency,
            BASE_CURRENCY,
            BASE_FX_PROVIDER,
            valuation_date,
        )
        .await?
        .and_then(fx_candidate);

        let previous = if let Some(latest) = latest.as_ref().filter(|_| include_previous) {
            fx_rates::find_previous_before(
                pool,
                &instrument.currency,
                BASE_CURRENCY,
                BASE_FX_PROVIDER,
                latest.date,
            )
            .await?
            .and_then(fx_candidate)
        } else {
            None
        };

        (latest, previous)
    };

    Ok(PositionInputs {
        has_price_coverage,
        has_subunit_mapping,
        latest_price,
        previous_price,
        latest_fx,
        previous_fx,
    })
}

pub(super) async fn load_opening_inputs(
    pool: &SqlitePool,
    instrument: &instruments::InstrumentRow,
    start_date: NaiveDate,
    steps: &[SplitStep],
) -> Result<(Option<ValuationPrice>, Option<FxCandidate>), ApiError> {
    let price = effective_prices::valuation_before(pool, instrument.id, start_date)
        .await?
        .map(|close| close.into_price(steps));
    let fx = if instrument.currency.eq_ignore_ascii_case(BASE_CURRENCY) {
        None
    } else {
        fx_rates::find_previous_before(
            pool,
            &instrument.currency,
            BASE_CURRENCY,
            BASE_FX_PROVIDER,
            start_date,
        )
        .await?
        .and_then(fx_candidate)
    };
    Ok((price, fx))
}

pub(super) fn serialize_availability<T, F>(value: &Availability<T>, f: F) -> AvailabilityResponse
where
    F: Fn(&T) -> String,
{
    match value {
        Availability::Available(value) => AvailabilityResponse::Available { value: f(value) },
        Availability::Unavailable { reasons } => AvailabilityResponse::Unavailable {
            reasons: reasons.iter().map(serialize_valuation_reason).collect(),
        },
    }
}

pub(super) fn serialize_valuation_reason(reason: &ValuationReason) -> String {
    match reason {
        ValuationReason::MissingPrice => "missing_price".to_string(),
        ValuationReason::PriceInSubunitCurrency => "price_in_subunit_currency".to_string(),
        ValuationReason::SplitScaleUnknown => "split_scale_unknown".to_string(),
        ValuationReason::MissingFx => "missing_fx".to_string(),
        ValuationReason::MissingPreviousClose => "missing_previous_close".to_string(),
        ValuationReason::PreviousCloseSourceMismatch => {
            "previous_close_source_mismatch".to_string()
        }
        ValuationReason::MissingPreviousFx => "missing_previous_fx".to_string(),
        ValuationReason::StalePrice { trading_days } => {
            format!("stale_price_{}_days", trading_days)
        }
        ValuationReason::StaleFx { trading_days } => {
            format!("stale_fx_{}_days", trading_days)
        }
        ValuationReason::ZeroCostBasis => "zero_cost_basis".to_string(),
        ValuationReason::ZeroPreviousMarketValue => "zero_previous_market_value".to_string(),
        ValuationReason::BaseCostBasisUnavailable { .. } => {
            "base_cost_basis_unavailable".to_string()
        }
        ValuationReason::MissingStartPrice => "missing_start_price".to_string(),
        ValuationReason::MissingEndPrice => "missing_end_price".to_string(),
        ValuationReason::MissingStartFx => "missing_start_fx".to_string(),
        ValuationReason::MissingEndFx => "missing_end_fx".to_string(),
        ValuationReason::MissingTransactionPrice { transaction_id } => {
            format!("missing_transaction_price_{transaction_id}")
        }
        ValuationReason::MissingTransactionFx { transaction_id } => {
            format!("missing_transaction_fx_{transaction_id}")
        }
        ValuationReason::ZeroOrInvalidPerformanceDenominator => {
            "zero_or_invalid_performance_denominator".to_string()
        }
        ValuationReason::PerformanceDidNotConverge => "performance_did_not_converge".to_string(),
    }
}

pub(super) fn price_snapshot_response(
    snapshot: &crate::domain::PriceSnapshot,
) -> PriceSnapshotResponse {
    PriceSnapshotResponse {
        date: snapshot.date.format("%Y-%m-%d").to_string(),
        close: money_string(snapshot.close),
        currency: snapshot.currency.clone(),
        source: snapshot.source.as_str().to_owned(),
        freshness: serialize_freshness(snapshot.freshness),
    }
}

pub(super) fn fx_snapshot_response(snapshot: &crate::domain::FxSnapshot) -> FxSnapshotResponse {
    FxSnapshotResponse {
        date: snapshot.date.format("%Y-%m-%d").to_string(),
        rate: snapshot.rate.to_string(),
        base: snapshot.base.clone(),
        quote: snapshot.quote.clone(),
        freshness: serialize_freshness(snapshot.freshness),
    }
}

// Preserve Holdings' gain-percent display, including a rounded negative zero.
pub(super) fn gain_percent_string(value: &Decimal) -> String {
    format!("{value:.2}")
}

pub(super) fn money_string(value: Decimal) -> String {
    let rounded = value.round_dp(2);
    if rounded.is_zero() {
        return "0.00".to_owned();
    }

    let raw = rounded.to_string();
    match raw.split_once('.') {
        Some((whole, fractional)) => {
            let two_digits = match fractional.len() {
                0 => "00".to_owned(),
                1 => format!("{fractional}0"),
                _ => fractional[..2].to_owned(),
            };
            format!("{whole}.{two_digits}")
        }
        None => format!("{raw}.00"),
    }
}

fn fx_candidate(row: fx_rates::FxRateRow) -> Option<FxCandidate> {
    let date = row.date_value().ok()?;
    let rate = row.rate_decimal().ok()?;
    Some(FxCandidate {
        date,
        rate,
        base: row.base,
        quote: row.quote,
    })
}

pub(super) fn staler_freshness(left: DataFreshness, right: DataFreshness) -> DataFreshness {
    fn rank(freshness: DataFreshness) -> (u8, i64) {
        match freshness {
            DataFreshness::Fresh => (0, 0),
            DataFreshness::MinorStale { trading_days } => (1, trading_days),
            DataFreshness::WarningStale { trading_days } => (2, trading_days),
        }
    }

    if rank(left) >= rank(right) {
        left
    } else {
        right
    }
}

pub(super) fn serialize_freshness(freshness: DataFreshness) -> String {
    match freshness {
        DataFreshness::Fresh => "fresh".to_string(),
        DataFreshness::MinorStale { trading_days } => {
            format!("minor_stale_{}_days", trading_days)
        }
        DataFreshness::WarningStale { trading_days } => {
            format!("warning_stale_{}_days", trading_days)
        }
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;

    use super::{money_string, serialize_valuation_reason};
    use crate::domain::ValuationReason;

    #[test]
    fn money_string_formats_two_decimals_and_normalizes_negative_zero() {
        assert_eq!(money_string(dec!(12.3)), "12.30");
        assert_eq!(money_string(dec!(-0.001)), "0.00");
    }

    #[test]
    fn serializes_previous_close_source_mismatch() {
        assert_eq!(
            serialize_valuation_reason(&ValuationReason::PreviousCloseSourceMismatch),
            "previous_close_source_mismatch"
        );
    }
}
