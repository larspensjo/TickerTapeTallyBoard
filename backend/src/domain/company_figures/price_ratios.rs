use super::{
    divide, evaluate_eps_consistency, fx_cross, quarters, EpsConsistency, EpsConsistencyState,
    Figure, FxConversion, FxRate, Price, Quarter, Reason, ShareBasis, ShareBasisState,
    ShareMeasure,
};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

#[derive(Clone, Copy)]
pub(super) enum Aggregation {
    TrailingFour,
    SingleQuarterAnnualised,
}

impl Aggregation {
    pub(super) fn eps_consistency(self, quarters: &[Quarter]) -> EpsConsistency {
        let minimum_pairs = match self {
            Self::TrailingFour => 3,
            Self::SingleQuarterAnnualised => 1,
        };
        evaluate_eps_consistency(quarters, minimum_pairs)
    }
}

pub(super) struct PriceRatios {
    pub(super) pe: Figure,
    pub(super) ps: Figure,
    pub(super) fx_conversion: Option<FxConversion>,
    pub(super) eps_consistency: EpsConsistency,
}

/// Value the supplied quarter window, ordered from oldest to newest.
pub(super) fn compute(
    quarters: &[Quarter],
    aggregation: Aggregation,
    price: Option<&Price>,
    rates: &[FxRate],
    basis: &ShareBasis,
    split_since_report: bool,
) -> PriceRatios {
    let price = price
        .filter(|p| p.close > Decimal::ZERO)
        .ok_or_else(|| Reason::new("price_unavailable"))
        .and_then(|price| {
            if split_since_report {
                Err(Reason::new("split_since_report"))
            } else {
                Ok(price)
            }
        });
    compute_at(quarters, aggregation, price, rates, basis, |_| Ok(()))
}

pub(super) fn compute_at(
    quarters: &[Quarter],
    aggregation: Aggregation,
    price: Result<&Price, Reason>,
    rates: &[FxRate],
    basis: &ShareBasis,
    accept_fx: impl FnOnce(&FxConversion) -> Result<(), Reason>,
) -> PriceRatios {
    let eps_consistency = aggregation.eps_consistency(quarters);
    let ratio_inputs = || -> Result<(&Price, Option<FxConversion>), Reason> {
        let price = price?;
        if basis.state != ShareBasisState::Established {
            return Err(basis.reason());
        }
        if let (Aggregation::SingleQuarterAnnualised, [quarter]) = (aggregation, quarters) {
            if let Some(reason) = quarter
                .sales
                .reasons
                .iter()
                .find(|r| r.code == "report_currency_changed")
            {
                return Err(reason.clone());
            }
            if quarter.currency.is_none()
                && quarter
                    .eps
                    .reasons
                    .iter()
                    .any(|r| r.code == "split_since_report")
            {
                return Err(Reason::new("split_since_report"));
            }
        }
        let currency = quarters
            .iter()
            .find_map(|q| q.currency.as_deref())
            .ok_or_else(|| {
                Reason::new(match aggregation {
                    Aggregation::TrailingFour => "too_few_quarters",
                    Aggregation::SingleQuarterAnnualised => "quarter_currency_missing",
                })
            })?;
        let conversion = if currency == price.currency {
            None
        } else {
            let fx = fx_cross(currency, &price.currency, price.date, rates)?;
            accept_fx(&fx)?;
            Some(fx)
        };
        Ok((price, conversion))
    };
    let (price, mut fx_conversion) = match ratio_inputs() {
        Ok(inputs) => inputs,
        Err(reason) => {
            return PriceRatios {
                pe: Figure::missing(reason.clone()),
                ps: Figure::missing(reason),
                fx_conversion: None,
                eps_consistency,
            };
        }
    };

    let (eps, revenue, shares, loss_code, missing_shares_code) = match aggregation {
        Aggregation::TrailingFour => (
            quarters::ttm(quarters.iter().map(|q| &q.eps)),
            quarters::ttm(quarters.iter().map(|q| &q.sales)),
            quarters.iter().rev().find_map(|q| q.shares),
            "loss_making",
            "share_basis_unverified",
        ),
        Aggregation::SingleQuarterAnnualised => {
            let [quarter] = quarters else {
                unreachable!("single-quarter aggregation requires exactly one quarter");
            };
            let annualise = |mut figure: Figure| {
                figure.value = figure.value.map(|value| value * dec!(4));
                figure
            };
            (
                annualise(quarter.eps.clone()),
                annualise(quarter.sales.clone()),
                quarter.shares,
                "loss_quarter",
                if quarter.shares_split_excluded {
                    "split_since_report"
                } else {
                    "quarter_shares_missing"
                },
            )
        }
    };
    let fx = fx_conversion.as_ref().map_or(Decimal::ONE, |fx| fx.rate);
    let mut pe = divide(&Figure::available(price.close, vec![]), &eps, loss_code);
    if let Some(v) = pe.value.as_mut() {
        *v /= fx;
    }
    // Validate the selected count so only missing reports allow a fallback.
    let mut ps = match shares.filter(|s| *s > Decimal::ZERO) {
        Some(shares) => divide(
            &Figure::available(
                price.close * shares / fx,
                match quarters.first().map(|q| q.share_measure) {
                    Some(ShareMeasure::Ordinary) => vec![Reason::new("share_count_undiluted")],
                    _ => vec![],
                },
            ),
            &revenue,
            "non_positive_revenue",
        ),
        None => Figure::unavailable(missing_shares_code),
    };

    if matches!(
        eps_consistency.state,
        EpsConsistencyState::Approximate | EpsConsistencyState::Inconsistent
    ) {
        let severe = eps_consistency.state == EpsConsistencyState::Inconsistent;
        for f in [&mut pe, &mut ps] {
            if f.value.is_none() {
                continue;
            }
            let reason = Reason::detail(
                if severe {
                    "figures_inconsistent"
                } else {
                    "figures_disagree"
                },
                format!(
                    "{:.1}%",
                    eps_consistency
                        .gap_percent
                        .expect("evaluated gap")
                        .round_dp(1)
                ),
            );
            if severe {
                *f = Figure::missing(reason);
            } else {
                f.warn(reason);
            }
        }
    }
    for (f, bound) in [(&mut pe, dec!(1)), (&mut ps, dec!(0.05))] {
        if f.value.is_some_and(|v| v < bound) {
            *f = Figure::unavailable("implausible_ratio");
        }
    }
    if matches!(aggregation, Aggregation::TrailingFour) && pe.value.is_none() && ps.value.is_none()
    {
        fx_conversion = None;
    }
    PriceRatios {
        pe,
        ps,
        fx_conversion,
        eps_consistency,
    }
}
