use super::{
    divide, evaluate_eps_consistency, fx_cross, quarters, EpsConsistency, EpsConsistencyState,
    Figure, FxConversion, FxRate, Price, Quarter, Reason, ShareBasis, ShareBasisState,
};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

#[derive(Clone, Copy)]
pub(super) enum Aggregation {
    TrailingFour,
}

impl Aggregation {
    pub(super) fn eps_consistency(self, quarters: &[Quarter]) -> EpsConsistency {
        let minimum_pairs = match self {
            Self::TrailingFour => 3,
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
    let eps_consistency = aggregation.eps_consistency(quarters);
    let ratio_inputs = || -> Result<(&Price, Option<FxConversion>), Reason> {
        let price = price
            .filter(|p| p.close > Decimal::ZERO)
            .ok_or_else(|| Reason::new("price_unavailable"))?;
        if split_since_report {
            return Err(Reason::new("split_since_report"));
        }
        if basis.state != ShareBasisState::Established {
            return Err(basis.reason());
        }
        let currency = quarters
            .iter()
            .find_map(|q| q.currency.as_deref())
            .ok_or_else(|| Reason::new("too_few_quarters"))?;
        let conversion = if currency == price.currency {
            None
        } else {
            Some(fx_cross(currency, &price.currency, price.date, rates)?)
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

    let (eps, revenue, shares, loss_code) = match aggregation {
        Aggregation::TrailingFour => (
            quarters::ttm(quarters.iter().map(|q| &q.eps)),
            quarters::ttm(quarters.iter().map(|q| &q.sales)),
            quarters.iter().rev().find_map(|q| q.shares),
            "loss_making",
        ),
    };
    let fx = fx_conversion.as_ref().map_or(Decimal::ONE, |fx| fx.rate);
    let mut pe = divide(&Figure::available(price.close, vec![]), &eps, loss_code);
    if let Some(v) = pe.value.as_mut() {
        *v /= fx;
    }
    // Validate the selected count so only missing reports allow a fallback.
    let mut ps = match shares.filter(|s| *s > Decimal::ZERO) {
        Some(shares) => divide(
            &Figure::available(price.close * shares / fx, vec![]),
            &revenue,
            "non_positive_revenue",
        ),
        None => Figure::unavailable("share_basis_unverified"),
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
    if pe.value.is_none() && ps.value.is_none() {
        fx_conversion = None;
    }
    PriceRatios {
        pe,
        ps,
        fx_conversion,
        eps_consistency,
    }
}
