use super::{
    price_ratios::{self, Aggregation, PriceRatios},
    quarters::{self, one_measure},
    unit_check::ShareBases,
    Figure, FxConversion, FxRate, Inputs, Price, Quarter, Reason, ShareBasis,
};
use crate::domain::{
    market_snapshot::trading_days_stale, split_restatement::close_needs_restatement, ProviderCode,
};
use chrono::NaiveDate;
use rust_decimal::Decimal;

const QUARTER_END_TOLERANCE_WEEKDAYS: i64 = 5;

#[derive(Clone, Debug)]
pub struct QuarterEndClose {
    pub period_end: NaiveDate,
    /// The effective close on or before the period end, if one was located.
    pub close: Option<LocatedClose>,
}

#[derive(Clone, Debug)]
pub struct LocatedClose {
    pub price: Price,
    pub provider: ProviderCode,
    /// UTC date of the stored fetch instant.
    pub fetched_on: NaiveDate,
    pub split_adjusted_at_fetch: bool,
    /// Rates resolved at this close date, independently of headline and evidence FX.
    pub fx: Vec<FxRate>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuarterValuation {
    pub price: Option<Price>,
    pub fx_conversion: Option<FxConversion>,
    pub pe: Figure,
    pub ps: Figure,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LatestQuarterNow {
    pub period_end: NaiveDate,
    pub valuation: QuarterValuation,
}

impl QuarterValuation {
    fn blocked(price: Option<&Price>, figure: &Figure) -> Self {
        Self {
            price: price.cloned(),
            fx_conversion: None,
            pe: figure.clone(),
            ps: figure.clone(),
        }
    }

    fn from_ratios(price: Option<&Price>, ratios: PriceRatios) -> Self {
        Self {
            price: price.cloned(),
            fx_conversion: ratios.fx_conversion,
            pe: ratios.pe,
            ps: ratios.ps,
        }
    }
}

pub(super) fn attach_bars(
    grid: &mut [Quarter],
    input: &Inputs<'_>,
    bases: &ShareBases,
    blocked: Option<&Figure>,
) {
    let start = grid.len().saturating_sub(quarters::CARD_QUARTERS);
    if let Some(figure) = blocked {
        for quarter in &mut grid[start..] {
            let price = located_close(input, quarter.period_end).map(|close| &close.price);
            quarter.valuation = Some(QuarterValuation::blocked(price, figure));
        }
        return;
    }

    // Historical ratios use today's split cutoff. The display grid retains the
    // headline price-date basis for its EPS bars and the now entry.
    let splits: Vec<_> = input
        .splits
        .iter()
        .copied()
        .filter(|s| *s <= input.today)
        .collect();
    let card = quarters::card_quarters(input.values, &splits);
    for (quarter, bar) in grid[start..].iter_mut().zip(&card) {
        quarter.valuation = Some(value_bar(bar, input, bases, &splits));
    }
}

pub(super) fn now(
    quarter: &Quarter,
    input: &Inputs<'_>,
    bases: &ShareBases,
    split_since_report: impl Fn(&ShareBasis) -> bool,
    blocked: Option<&Figure>,
) -> LatestQuarterNow {
    let valuation = if let Some(figure) = blocked {
        QuarterValuation::blocked(input.price, figure)
    } else {
        // One quarter is its own calculation and chooses its own measures.
        let own = one_measure([quarter]);
        let basis = bases.of(own[0].share_measure);
        let ratios = price_ratios::compute(
            &own,
            Aggregation::SingleQuarterAnnualised,
            input.price,
            input.fx,
            basis,
            split_since_report(basis),
        );
        QuarterValuation::from_ratios(input.price, ratios)
    };
    LatestQuarterNow {
        period_end: quarter.period_end,
        valuation,
    }
}

pub(super) fn located_close<'a>(
    input: &Inputs<'a>,
    period_end: NaiveDate,
) -> Option<&'a LocatedClose> {
    input
        .quarter_closes
        .iter()
        .find(|entry| entry.period_end == period_end)
        .and_then(|entry| entry.close.as_ref())
}

fn value_bar(
    quarter: &Quarter,
    input: &Inputs<'_>,
    bases: &ShareBases,
    splits: &[NaiveDate],
) -> QuarterValuation {
    let close = located_close(input, quarter.period_end);
    let price = close.map(|close| &close.price);
    if quarter.missing {
        return QuarterValuation::blocked(price, &Figure::unavailable("quarter_missing"));
    }
    let rates = close.map(|close| close.fx.as_slice()).unwrap_or_default();
    let own = one_measure([quarter]);
    let ratios = price_ratios::compute_at(
        &own,
        Aggregation::SingleQuarterAnnualised,
        usable_close(quarter.period_end, close, splits),
        rates,
        bases.of(own[0].share_measure),
        |fx| check_fx_age(quarter.period_end, fx),
    );
    QuarterValuation::from_ratios(price, ratios)
}

pub(super) fn usable_close<'a>(
    end: NaiveDate,
    close: Option<&'a LocatedClose>,
    splits: &[NaiveDate],
) -> Result<&'a Price, Reason> {
    let close = close
        .filter(|close| close.price.date <= end && close.price.close > Decimal::ZERO)
        .ok_or_else(|| Reason::new("quarter_close_missing"))?;
    let price = &close.price;
    if too_old_for_quarter_end(end, price.date) {
        return Err(Reason::detail("quarter_close_too_old", price.date));
    }
    if let Some(split) = splits
        .iter()
        .copied()
        .filter(|split| {
            *split > price.date
                && close_needs_restatement(close.split_adjusted_at_fetch, close.fetched_on, *split)
        })
        .min()
    {
        return Err(Reason::detail("split_since_close", split));
    }
    Ok(price)
}

pub(super) fn check_fx_age(end: NaiveDate, fx: &FxConversion) -> Result<(), Reason> {
    for (currency, date) in [(&fx.from, fx.from_rate_date), (&fx.to, fx.to_rate_date)] {
        if too_old_for_quarter_end(end, date) {
            return Err(Reason::detail(
                "quarter_fx_too_old",
                format!("{currency} {date}"),
            ));
        }
    }
    Ok(())
}

/// Shared by every quarter-end close and exchange rate.
pub fn too_old_for_quarter_end(end: NaiveDate, date: NaiveDate) -> bool {
    trading_days_stale(end, date) > QUARTER_END_TOLERANCE_WEEKDAYS
}
