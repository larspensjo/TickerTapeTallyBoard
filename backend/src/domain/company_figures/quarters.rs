use super::{quarter_valuation::QuarterValuation, Figure, Reason, ReportedValue};
use crate::domain::calendar::month_end;
use crate::domain::fundamentals::{Metric, PeriodType};
use chrono::{Months, NaiveDate};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use std::collections::BTreeSet;

pub(crate) const CARD_QUARTERS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Quarter {
    pub period_end: NaiveDate,
    pub missing: bool,
    pub sales_missing: bool,
    pub eps_missing: bool,
    pub currency: Option<String>,
    pub sales: Figure,
    pub eps: Figure,
    pub net_income: Figure,
    pub shares: Option<Decimal>,
    pub valuation: Option<QuarterValuation>,
    pub(super) shares_split_excluded: bool,
    /// The share count behind `eps` and `shares`.
    pub share_measure: ShareMeasure,
    /// The other measures. A calculation swaps them in for its whole window.
    pub substitute: Substitute,
    pub(super) allowed: SubstitutesAllowed,
}

/// Substitutes stand in for withdrawn series. They do not fill single gaps in series
/// the provider still sends, so such figures stay as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SubstitutesAllowed {
    pub(super) sales: bool,
    pub(super) shares: bool,
}

impl SubstitutesAllowed {
    pub(super) fn decide(grid: &[Quarter], market_value_is_recent: bool) -> Self {
        let recent = &grid[grid.len().saturating_sub(4)..];
        let withdrawn = |sent: &dyn Fn(&Quarter) -> bool| {
            !market_value_is_recent
                || !recent.last().is_some_and(sent)
                || recent.iter().filter(|q| sent(q)).count() < 3
        };
        Self {
            sales: withdrawn(&|q| q.sales.value.is_some()),
            shares: withdrawn(&|q| q.eps.value.is_some())
                || recent.iter().all(|q| q.shares.is_none()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareMeasure {
    Diluted,
    Ordinary,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Substitute {
    pub sales: Figure,
    pub eps: Figure,
    pub shares: Option<Decimal>,
    shares_split_excluded: bool,
}

impl Quarter {
    /// Earnings per diluted share and the count behind them, whichever share
    /// measure is in use. Only these can disagree with each other.
    pub(super) fn diluted(&self) -> (&Figure, Option<Decimal>) {
        match self.share_measure {
            ShareMeasure::Diluted => (&self.eps, self.shares),
            ShareMeasure::Ordinary => (&self.substitute.eps, self.substitute.shares),
        }
    }

    pub(super) fn shares_of(&self, measure: ShareMeasure) -> Option<Decimal> {
        if self.share_measure == measure {
            self.shares
        } else {
            self.substitute.shares
        }
    }

    /// Whether this quarter's two counts use the same unit; None without both.
    pub(super) fn counts_agree(&self) -> Option<bool> {
        Some(same_unit(
            self.shares_of(ShareMeasure::Diluted)?,
            self.shares_of(ShareMeasure::Ordinary)?,
        ))
    }

    fn use_ordinary(&mut self) {
        if self.share_measure == ShareMeasure::Diluted {
            std::mem::swap(&mut self.eps, &mut self.substitute.eps);
            std::mem::swap(&mut self.shares, &mut self.substitute.shares);
            std::mem::swap(
                &mut self.shares_split_excluded,
                &mut self.substitute.shares_split_excluded,
            );
            self.share_measure = ShareMeasure::Ordinary;
            self.eps_missing = self.eps.value.is_none();
        }
    }
}

/// Dilution, buybacks and issues stay well within this band; a different unit or an
/// unrestated split does not.
pub(super) fn same_unit(a: Decimal, b: Decimal) -> bool {
    b > Decimal::ZERO
        && a.checked_div(b)
            .is_some_and(|ratio| (dec!(0.80)..=dec!(1.25)).contains(&ratio))
}

/// Use ordinary shares throughout. Counts that jump cannot belong to one calculation.
pub(super) fn undiluted(mut window: Vec<Quarter>) -> Vec<Quarter> {
    window.iter_mut().for_each(Quarter::use_ordinary);
    let counts: Vec<_> = window.iter().filter_map(|q| q.shares).collect();
    let jumps = counts
        .iter()
        .max()
        .zip(counts.iter().min())
        .is_some_and(|(max, min)| !same_unit(*max, *min));
    if jumps {
        for quarter in &mut window {
            quarter.eps = Figure::unavailable("unit_share_counts_differ");
            quarter.eps_missing = true;
        }
    }
    window
}

/// Choose one revenue measure and one share measure for every quarter of a
/// calculation. The substitute is used only when it covers more quarters, so a sum
/// or comparison never mixes measures and complete old figures stay as they are.
pub fn one_measure<'a>(quarters: impl IntoIterator<Item = &'a Quarter>) -> Vec<Quarter> {
    let mut window: Vec<Quarter> = quarters.into_iter().cloned().collect();
    let count = |usable: &dyn Fn(&Quarter) -> bool| window.iter().filter(|q| usable(q)).count();
    let operating = window.iter().all(|q| q.allowed.sales)
        && count(&|q| q.substitute.sales.value.is_some()) > count(&|q| q.sales.value.is_some());
    let (diluted, ordinary) = (
        count(&|q| q.eps.value.is_some()),
        count(&|q| q.substitute.eps.value.is_some()),
    );
    let only_ordinary_shares = ordinary == 0
        && diluted == 0
        && count(&|q| q.shares.is_some()) == 0
        && count(&|q| q.substitute.shares.is_some()) > 0;
    let use_ordinary =
        window.iter().all(|q| q.allowed.shares) && (ordinary > diluted || only_ordinary_shares);
    for quarter in &mut window {
        if operating {
            std::mem::swap(&mut quarter.sales, &mut quarter.substitute.sales);
            quarter.sales_missing = quarter.sales.value.is_none();
        }
    }
    if use_ordinary {
        window = undiluted(window);
    }
    window
}

fn shift(date: NaiveDate, months: i32) -> NaiveDate {
    month_end(
        if months < 0 {
            date.checked_sub_months(Months::new(months.unsigned_abs()))
        } else {
            date.checked_add_months(Months::new(months as u32))
        }
        .expect("supported quarter date"),
    )
    .expect("supported quarter month end")
}
pub fn quarter_grid(values: &[ReportedValue], splits: &[NaiveDate]) -> Vec<Quarter> {
    build_grid(values, splits, GridWindow::Full)
}

pub(super) fn trailing_quarters(values: &[ReportedValue], splits: &[NaiveDate]) -> Vec<Quarter> {
    build_grid(values, splits, GridWindow::Trailing)
}

pub(crate) fn card_quarters(values: &[ReportedValue], splits: &[NaiveDate]) -> Vec<Quarter> {
    build_grid(values, splits, GridWindow::Card)
}

pub fn card_quarter_ends(values: &[ReportedValue]) -> Vec<NaiveDate> {
    let (_, mut dates) = grid_dates(values);
    dates.split_off(dates.len().saturating_sub(CARD_QUARTERS))
}

enum GridWindow {
    Full,
    Trailing,
    Card,
}

fn grid_dates(values: &[ReportedValue]) -> (BTreeSet<NaiveDate>, Vec<NaiveDate>) {
    let ends: BTreeSet<_> = values
        .iter()
        .filter(|v| v.input.period_type == PeriodType::Quarter)
        .map(|v| v.input.period_end)
        .collect();
    // Near-duplicate period ends cannot represent two quarters. Prefer the later
    // end defensively, including when a source supplies a corrected period end.
    let mut distinct = Vec::new();
    for end in ends.into_iter().rev() {
        if distinct
            .last()
            .is_none_or(|later: &NaiveDate| (*later - end).num_days() >= 80)
        {
            distinct.push(end);
        }
    }
    let ends: BTreeSet<_> = distinct.into_iter().collect();
    let mut dates: Vec<NaiveDate> = Vec::new();
    for end in &ends {
        if let Some(previous) = dates.last().copied() {
            let gap = (*end - previous).num_days();
            let steps = if (80..=100).contains(&gap) {
                1
            } else {
                ((gap as f64 / 91.3).round() as i32).max(1)
            };
            for n in 1..steps {
                dates.push(shift(previous, n * 3));
            }
        }
        dates.push(*end);
    }
    (ends, dates)
}

fn build_grid(values: &[ReportedValue], splits: &[NaiveDate], window: GridWindow) -> Vec<Quarter> {
    let (ends, dates) = grid_dates(values);
    let reported = |date: NaiveDate, metric: Metric, period: PeriodType| {
        values.iter().find(|v| {
            v.input.period_end == date && v.input.metric == metric && v.input.period_type == period
        })
    };
    let predates_split = |v: &ReportedValue| {
        splits
            .iter()
            .any(|s| *s > v.input.period_end && *s > v.fetched_on)
    };
    let split_excludes = |v: &ReportedValue| {
        matches!(v.input.metric, Metric::DilutedEps | Metric::DilutedShares) && predates_split(v)
    };
    let get = |date, metric, period| reported(date, metric, period).filter(|v| !split_excludes(v));
    let additive = |date: NaiveDate, metric: Metric| -> Option<(Decimal, Option<String>)> {
        if let Some(v) = get(date, metric, PeriodType::Quarter) {
            return Some((v.input.value, v.input.currency.clone()));
        }
        // Annual data covers exactly four grid slots ending at an actually stored
        // quarter. A same-measure annual value can fill precisely one missing slot.
        for annual in values.iter().filter(|v| {
            v.input.metric == metric
                && v.input.period_type == PeriodType::Annual
                && ends.contains(&v.input.period_end)
        }) {
            let Some(last) = dates.iter().position(|d| *d == annual.input.period_end) else {
                continue;
            };
            if last < 3 {
                continue;
            }
            let window = &dates[last - 3..=last];
            if !window.contains(&date)
                || (window[3] - window[0]).num_days() < 240
                || (window[3] - window[0]).num_days() > 300
            {
                continue;
            }
            let others: Option<Vec<_>> = window
                .iter()
                .filter(|d| **d != date)
                .map(|d| {
                    get(*d, metric, PeriodType::Quarter)
                        .filter(|v| v.input.currency == annual.input.currency)
                })
                .collect();
            if let Some(others) = others {
                return Some((
                    annual.input.value - others.iter().map(|v| v.input.value).sum::<Decimal>(),
                    annual.input.currency.clone(),
                ));
            }
        }
        None
    };
    dates
        .iter()
        .skip(match window {
            GridWindow::Full => 0,
            GridWindow::Trailing => dates.len().saturating_sub(5),
            GridWindow::Card => dates.len().saturating_sub(CARD_QUARTERS),
        })
        .map(|date| {
            let revenue = additive(*date, Metric::Revenue);
            let income = additive(*date, Metric::DilutedNetIncome)
                .or_else(|| additive(*date, Metric::CommonNetIncome));
            let raw_shares = reported(*date, Metric::DilutedShares, PeriodType::Quarter);
            let shares_split_excluded = raw_shares.is_some_and(split_excludes);
            let shares = raw_shares
                .filter(|_| !shares_split_excluded)
                .map(|v| v.input.value);
            let raw_eps = reported(*date, Metric::DilutedEps, PeriodType::Quarter);
            let reported_eps = raw_eps.filter(|v| !split_excludes(v));
            let eps = if matches!(window, GridWindow::Card) && raw_eps.is_some_and(split_excludes) {
                Figure::unavailable("split_since_report")
            } else if let Some(v) = reported_eps {
                Figure::available(v.input.value, vec![])
            } else if let (Some((n, _)), Some(s)) = (&income, shares.filter(|s| *s > Decimal::ZERO))
            {
                Figure::available(*n / s, vec![Reason::new("eps_derived_from_net_income")])
            } else if values.iter().any(|v| {
                v.input.period_end == *date
                    && v.input.period_type == PeriodType::Quarter
                    && split_excludes(v)
            }) {
                Figure::unavailable("split_since_report")
            } else {
                Figure::unavailable("quarter_missing")
            };
            let currencies: BTreeSet<_> = revenue
                .as_ref()
                .and_then(|v| v.1.clone())
                .into_iter()
                .chain(income.as_ref().and_then(|v| v.1.clone()))
                .chain(reported_eps.and_then(|v| v.input.currency.clone()))
                .collect();
            let mut currency = currencies.iter().next().cloned();
            let changed = currencies.len() > 1;
            let figure = |v: Option<(Decimal, Option<String>)>| {
                if changed {
                    Figure::unavailable("report_currency_changed")
                } else {
                    v.map(|v| Figure::available(v.0, vec![]))
                        .unwrap_or_else(|| Figure::unavailable("quarter_missing"))
                }
            };
            let sales = figure(revenue);
            let substitute = {
                let operating = additive(*date, Metric::OperatingRevenue);
                let conflicts = changed
                    || matches!((&currency, &operating), (Some(known), Some((_, Some(own)))) if known != own);
                let raw_shares = reported(*date, Metric::OrdinaryShares, PeriodType::Quarter);
                let shares_split_excluded = raw_shares.is_some_and(predates_split);
                let shares = raw_shares
                    .filter(|_| !shares_split_excluded)
                    .map(|v| v.input.value);
                if currency.is_none() {
                    currency = operating.as_ref().and_then(|v| v.1.clone());
                }
                Substitute {
                    sales: match operating {
                        Some(_) if conflicts => Figure::unavailable("report_currency_changed"),
                        Some((value, _)) => Figure::available(
                            value,
                            vec![Reason::new("sales_from_operating_revenue")],
                        ),
                        None => Figure::unavailable("quarter_missing"),
                    },
                    eps: match (&income, shares.filter(|s| *s > Decimal::ZERO)) {
                        _ if changed => Figure::unavailable("report_currency_changed"),
                        (Some((income, _)), Some(shares)) => Figure::available(
                            *income / shares,
                            vec![Reason::new("share_count_undiluted")],
                        ),
                        _ if shares_split_excluded => Figure::unavailable("split_since_report"),
                        _ => Figure::unavailable("quarter_missing"),
                    },
                    shares,
                    shares_split_excluded,
                }
            };
            let eps = if changed {
                Figure::unavailable("report_currency_changed")
            } else {
                eps
            };
            Quarter {
                period_end: *date,
                missing: !ends.contains(date),
                sales_missing: sales.value.is_none(),
                eps_missing: eps.value.is_none(),
                currency,
                sales,
                net_income: figure(income),
                shares,
                eps,
                valuation: None,
                shares_split_excluded,
                share_measure: ShareMeasure::Diluted,
                substitute,
                allowed: SubstitutesAllowed {
                    sales: true,
                    shares: true,
                },
            }
        })
        .collect()
}

pub(super) fn ttm<'a>(slots: impl Iterator<Item = &'a Figure>) -> Figure {
    let slots: Vec<_> = slots.collect();
    if let Some(f) = slots.iter().find(|f| {
        f.reasons
            .iter()
            .any(|r| r.code == "report_currency_changed")
    }) {
        return (*f).clone();
    }
    let usable: Vec<_> = slots.iter().filter(|f| f.value.is_some()).collect();
    if usable.len() < 3 {
        return Figure::unavailable("too_few_quarters");
    }
    let mut reasons = Vec::new();
    for f in &usable {
        for reason in &f.reasons {
            if !reasons.contains(reason) {
                reasons.push(reason.clone());
            }
        }
    }
    let mut sum: Decimal = usable.iter().filter_map(|f| f.value).sum();
    if usable.len() == 3 {
        sum = sum * Decimal::from(4) / Decimal::from(3);
        reasons.push(Reason::new("ttm_from_three_quarters"));
    }
    Figure::available(sum, reasons)
}
