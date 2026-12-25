//! Evidence for how many reported shares one listing unit represents.
use super::{
    fx_cross, quarter_valuation,
    quarters::{one_measure, same_unit, undiluted},
    Inputs, Quarter, ShareBasis, ShareBasisState, ShareMeasure,
};
use crate::domain::fundamentals::{FundamentalValue, Metric, PeriodType};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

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

/// One verdict per share measure. Yahoo counts some receipts' diluted shares per
/// receipt and their ordinary shares per underlying share, so evidence for one
/// measure never approves the other.
pub(super) struct ShareBases {
    diluted: ShareBasis,
    ordinary: ShareBasis,
    /// The diluted verdict rests on the ordinary one, not on its own evidence.
    carried: bool,
    /// No trailing quarter reports two counts in different units.
    counts_agree: bool,
    /// The ordinary count the evidence was checked with.
    ordinary_count: Option<Decimal>,
}

impl ShareBases {
    pub(super) fn establish(input: &Inputs<'_>, grid: &[Quarter]) -> Self {
        let latest = |measure| grid.iter().rev().take(4).find_map(|q| q.shares_of(measure));
        let from_market = |measure| market_value_basis(input, latest(measure));
        // The same quarters on every page, so all pages reach the same verdict.
        let counts_agree = grid
            .iter()
            .rev()
            .take(5)
            .all(|q| q.counts_agree() != Some(false));
        if recent_market_value(input.values.iter().map(|v| &v.input), input.today).is_some() {
            return Self {
                diluted: from_market(ShareMeasure::Diluted),
                ordinary: from_market(ShareMeasure::Ordinary),
                carried: false,
                counts_agree,
                ordinary_count: latest(ShareMeasure::Ordinary),
            };
        }
        let ordinary = book_basis(input, grid);
        let carried = same_unit_as_ordinary(&ordinary, grid);
        Self {
            carried: carried.is_some(),
            diluted: carried.unwrap_or_else(|| from_market(ShareMeasure::Diluted)),
            ordinary,
            counts_agree,
            ordinary_count: checked_quarter(grid).and_then(ordinary_count),
        }
    }

    /// The measures one calculation uses, with the verdict for its share measure.
    pub(super) fn choose<'a>(
        &self,
        quarters: impl IntoIterator<Item = &'a Quarter>,
    ) -> (Vec<Quarter>, ShareBasis) {
        let mut window = one_measure(quarters);
        if self.only_ordinary_is_verified(&window) {
            window = undiluted(window);
        }
        let measure = window
            .first()
            .map_or(ShareMeasure::Diluted, |q| q.share_measure);
        let basis = match measure {
            ShareMeasure::Diluted => &self.diluted,
            ShareMeasure::Ordinary => &self.ordinary,
        };
        let covered = basis.state != ShareBasisState::Established
            || match measure {
                ShareMeasure::Diluted => !self.carried || self.carry_over_covers(&window),
                ShareMeasure::Ordinary => window.iter().all(|q| {
                    q.shares
                        .is_none_or(|s| self.ordinary_count.is_some_and(|c| same_unit(s, c)))
                }),
            };
        let basis = if covered {
            basis.clone()
        } else {
            ShareBasis::gap(basis.evidence_date, "unit_share_counts_differ")
        };
        (window, basis)
    }

    /// Earnings per diluted share can return without the count behind them. The
    /// complete, verified ordinary calculation is then the one that can be shown.
    fn only_ordinary_is_verified(&self, window: &[Quarter]) -> bool {
        let count = |usable: &dyn Fn(&Quarter) -> bool| window.iter().filter(|q| usable(q)).count();
        self.diluted.state == ShareBasisState::Unverified
            && self.diluted.gap.is_none()
            && self.ordinary.state == ShareBasisState::Established
            && window
                .iter()
                .all(|q| q.allowed.shares && q.share_measure == ShareMeasure::Diluted)
            && count(&|q| q.substitute.eps.value.is_some()) >= count(&|q| q.eps.value.is_some())
    }

    /// Every quarter's counts must agree with each other and with the verified count:
    /// two counts can change unit together. A quarter without a pair must also lie
    /// among quarters that all agree.
    fn carry_over_covers(&self, window: &[Quarter]) -> bool {
        window.iter().all(|q| {
            let own = q
                .shares_of(ShareMeasure::Ordinary)
                .or(q.shares_of(ShareMeasure::Diluted));
            q.counts_agree().unwrap_or(self.counts_agree)
                && own.is_none_or(|s| self.ordinary_count.is_some_and(|c| same_unit(s, c)))
        })
    }
}

/// Carry the ordinary verdict over to diluted shares only when one quarter reports
/// both counts and they clearly use the same unit.
fn same_unit_as_ordinary(ordinary: &ShareBasis, grid: &[Quarter]) -> Option<ShareBasis> {
    if ordinary.state == ShareBasisState::Unverified {
        return ordinary.gap.is_some().then(|| ordinary.clone());
    }
    let newest = grid
        .iter()
        .rev()
        .take(4)
        .find(|q| q.shares_of(ShareMeasure::Diluted).is_some())?;
    let same = newest.counts_agree() == Some(true);
    Some(if same {
        ordinary.clone()
    } else {
        ShareBasis::gap(ordinary.evidence_date, "unit_share_counts_differ")
    })
}

/// Yahoo's price-to-book at a quarter end is that day's price over the equity known
/// that day, which is the previous quarter's, per share counted at that same quarter.
/// Its shares therefore belong to the check; a buyback or issue during the quarter
/// would otherwise look like another unit.
fn book_basis(input: &Inputs<'_>, grid: &[Quarter]) -> ShareBasis {
    let old_market_value = input
        .values
        .iter()
        .filter(|v| v.input.metric == Metric::MarketCap)
        .map(|v| v.input.period_end)
        .max();
    let Some(latest) = grid.last() else {
        return ShareBasis::unverified(old_market_value);
    };
    let end = latest.period_end;
    let evidence = |metric| {
        input
            .values
            .iter()
            .map(|v| &v.input)
            .filter(move |v| v.metric == metric)
    };
    let Some(price_to_book) = evidence(Metric::PriceToBook).find(|v| v.period_end == end) else {
        return ShareBasis::unverified(old_market_value);
    };
    let gap = |code| ShareBasis::gap(Some(end), code);
    if (input.today - end).num_days() > 200 {
        return gap("unit_quarter_too_old");
    }
    if input.splits.iter().any(|s| *s > end && *s <= input.today) {
        return gap("unit_split_since_quarter");
    }
    // Equity and shares must describe the same quarter end.
    let previous = checked_quarter(grid);
    let Some(equity) = previous.and_then(|previous| {
        evidence(Metric::CommonEquity).find(|v| v.period_end == previous.period_end)
    }) else {
        return gap("unit_equity_missing");
    };
    if equity.value <= Decimal::ZERO || price_to_book.value <= Decimal::ZERO {
        return gap("unit_equity_not_positive");
    }
    let Some((shares, newest)) = previous
        .and_then(ordinary_count)
        .zip(ordinary_count(latest))
    else {
        return gap("unit_share_count_missing");
    };
    if !same_unit(newest, shares) {
        return gap("unit_share_counts_differ");
    }
    let close = quarter_valuation::located_close(input, end);
    let Ok(price) = quarter_valuation::usable_close(end, close, input.splits) else {
        return gap("unit_close_missing");
    };
    let rates = close.map(|c| c.fx.as_slice()).unwrap_or_default();
    let rate = match equity.currency.as_deref() {
        Some(currency) if currency == price.currency => Some(Decimal::ONE),
        Some(currency) => fx_cross(&price.currency, currency, price.date, rates)
            .ok()
            .filter(|fx| quarter_valuation::check_fx_age(end, fx).is_ok())
            .map(|fx| fx.rate),
        None => None,
    };
    let Some(rate) = rate else {
        return gap("unit_rate_missing");
    };
    let units = price
        .close
        .checked_mul(shares)
        .and_then(|v| v.checked_mul(rate))
        .zip(price_to_book.value.checked_mul(equity.value))
        .and_then(|(listed, reported)| reported.checked_div(listed));
    let Some(units) = units.filter(|u| *u > Decimal::ZERO) else {
        return gap("unit_ratio_unclear");
    };
    let mut result = gap("unit_ratio_unclear");
    // Ordinary listings measure within 0.5% of one; a wider band could hide a real ratio.
    if (dec!(0.95)..=dec!(1.05)).contains(&units) {
        result.state = ShareBasisState::Established;
    } else {
        result.apply_clean_ratio(units);
        result.estimated = true;
    }
    if result.state != ShareBasisState::Unverified {
        result.gap = None;
    }
    result
}

/// The reported quarter whose equity and shares lie behind the latest price-to-book.
fn checked_quarter(grid: &[Quarter]) -> Option<&Quarter> {
    let latest = grid.last()?;
    grid.iter()
        .rev()
        .find(|q| !q.missing && is_previous_quarter(q.period_end, latest.period_end))
}

fn ordinary_count(quarter: &Quarter) -> Option<Decimal> {
    quarter
        .shares_of(ShareMeasure::Ordinary)
        .filter(|s| *s > Decimal::ZERO)
}

/// Compare a recent market value with price × shares.
fn market_value_basis(input: &Inputs<'_>, shares: Option<Decimal>) -> ShareBasis {
    let evidence = input
        .values
        .iter()
        .filter(|v| v.input.metric == Metric::MarketCap)
        .max_by_key(|v| v.input.period_end);
    let mut result = ShareBasis::unverified(evidence.map(|v| v.input.period_end));
    let (Some(e), Some(price), Some(shares)) = (evidence, input.evidence_price, shares) else {
        return result;
    };
    if !(0..=MARKET_VALUE_MAX_AGE_DAYS).contains(&(input.today - e.input.period_end).num_days())
        || price.date > e.input.period_end
        || price.close <= Decimal::ZERO
        || shares <= Decimal::ZERO
        || e.input.value <= Decimal::ZERO
    {
        return result;
    }
    let currency = e.input.currency.as_deref().or_else(|| {
        let currencies: Vec<_> = input
            .values
            .iter()
            .filter(|v| v.input.metric == Metric::MarketCap)
            .filter_map(|v| v.input.currency.as_deref())
            .collect();
        (!currencies.is_empty() && currencies.iter().all(|c| *c == price.currency))
            .then_some(price.currency.as_str())
    });
    let Some(currency) = currency else {
        return result;
    };
    let cross = if price.currency == currency {
        Decimal::ONE
    } else {
        let Ok(fx) = fx_cross(&price.currency, currency, e.input.period_end, input.fx) else {
            return result;
        };
        fx.rate
    };
    let units = e.input.value / (price.close * shares * cross);
    if units <= Decimal::ZERO {
        return result;
    }
    if (dec!(0.80)..=dec!(1.25)).contains(&units) {
        result.state = ShareBasisState::Established;
        return result;
    }
    result.apply_clean_ratio(units);
    result
}
