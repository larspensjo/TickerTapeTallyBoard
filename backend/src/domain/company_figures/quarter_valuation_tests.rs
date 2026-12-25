use super::*;
use crate::domain::{
    fundamentals::{Metric, PeriodType},
    report_dates::{EstimateBasis, ReportExpectation},
    ProviderCode,
};

const HISTORICAL: &str = "2026-06-30";
const LATEST: &str = "2026-09-30";

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn close(end: &str, day: &str, value: Decimal, currency: &str) -> QuarterEndClose {
    QuarterEndClose {
        period_end: date(end),
        close: Some(LocatedClose {
            price: Price {
                date: date(day),
                close: value,
                currency: currency.into(),
                stale: false,
            },
            provider: ProviderCode::new("yahoo"),
            fetched_on: date("2026-11-04"),
            split_adjusted_at_fetch: true,
            fx: Vec::new(),
        }),
    }
}

fn rate(currency: &str, day: &str, value: Decimal) -> FxRate {
    FxRate {
        currency: currency.into(),
        date: date(day),
        sek_per_unit: value,
    }
}

struct Company {
    today: NaiveDate,
    values: Vec<ReportedValue>,
    price: Price,
    evidence_price: Option<Price>,
    splits: Vec<NaiveDate>,
    fx: Vec<FxRate>,
    source: SourceState,
    next_report: Option<ReportExpectation>,
}

impl Company {
    fn new() -> Self {
        let today = date("2026-11-04");
        let price = Price {
            date: today,
            close: dec!(160),
            currency: "SEK".into(),
            stale: false,
        };
        let mut company = Self {
            today,
            values: vec![ReportedValue {
                input: FundamentalValue {
                    period_type: PeriodType::Evidence,
                    period_end: today,
                    metric: Metric::MarketCap,
                    value: dec!(32000),
                    currency: Some("SEK".into()),
                },
                fetched_on: today,
            }],
            evidence_price: Some(price.clone()),
            price,
            splits: vec![],
            fx: vec![],
            source: SourceState {
                classification: Classification::Equity,
                status: LinkStatus::Usable,
                awaiting_figures: false,
                unreachable: false,
                last_success: None,
            },
            next_report: None,
        };
        for end in ["2025-09-30", "2025-12-31", "2026-03-31", HISTORICAL, LATEST] {
            company.add_quarter(end);
        }
        company
    }

    fn add_quarter(&mut self, end: &str) {
        let shares = if end == LATEST { dec!(200) } else { dec!(100) };
        for (metric, value) in [
            (Metric::Revenue, shares * dec!(10)),
            (Metric::DilutedNetIncome, shares * dec!(2)),
            (Metric::DilutedEps, dec!(2)),
            (Metric::DilutedShares, shares),
        ] {
            self.values.push(ReportedValue {
                input: FundamentalValue {
                    period_type: PeriodType::Quarter,
                    period_end: date(end),
                    metric,
                    value,
                    currency: Some("SEK".into()),
                },
                fetched_on: self.today,
            });
        }
    }

    fn metric(&mut self, end: &str, metric: Metric) -> &mut ReportedValue {
        self.values
            .iter_mut()
            .find(|v| v.input.period_end == date(end) && v.input.metric == metric)
            .unwrap()
    }

    fn remove_metric(&mut self, end: &str, metric: Metric) {
        self.values
            .retain(|v| v.input.period_end != date(end) || v.input.metric != metric);
    }

    fn currency(&mut self, end: &str, currency: &str) {
        for value in self
            .values
            .iter_mut()
            .filter(|v| v.input.period_end == date(end))
        {
            value.input.currency = Some(currency.into());
        }
    }

    fn inputs<'a>(&'a self, closes: &'a [QuarterEndClose]) -> Inputs<'a> {
        Inputs {
            today: self.today,
            values: &self.values,
            splits: &self.splits,
            price: Some(&self.price),
            quarter_closes: closes,
            evidence_price: self.evidence_price.as_ref(),
            fx: &self.fx,
            source: &self.source,
            next_report: self.next_report,
        }
    }

    fn with_closes(&self, closes: &[QuarterEndClose]) -> CompanyFigures {
        let mut closes = closes.to_vec();
        for close in closes.iter_mut().filter_map(|entry| entry.close.as_mut()) {
            close.fx.clone_from(&self.fx);
        }
        compute_card(&self.inputs(&closes))
    }

    fn historical(&self) -> QuarterValuation {
        let figures = self.with_closes(&[close(HISTORICAL, HISTORICAL, dec!(80), "SEK")]);
        bar(&figures, HISTORICAL).clone()
    }
}

fn bar<'a>(figures: &'a CompanyFigures, end: &str) -> &'a QuarterValuation {
    figures
        .quarters
        .iter()
        .find(|q| q.period_end == date(end))
        .unwrap()
        .valuation
        .as_ref()
        .unwrap()
}

fn complete(value: Decimal) -> Figure {
    Figure::available(value, vec![])
}

fn both_missing(valuation: &QuarterValuation, reason: Reason) {
    assert_eq!(valuation.pe, Figure::missing(reason.clone()));
    assert_eq!(valuation.ps, Figure::missing(reason));
}

#[test]
fn complete_bar_uses_its_own_shares_and_needs_no_fx_in_the_same_currency() {
    let valuation = Company::new().historical();
    assert_eq!(valuation.pe, complete(dec!(10))); // 80 / (2 × 4)
    assert_eq!(valuation.ps, complete(dec!(2))); // 80 × 100 / (1000 × 4)
    assert!(valuation.fx_conversion.is_none());
    assert_eq!(valuation.price.unwrap().date, date(HISTORICAL));
}

#[test]
fn missing_report_currency_has_a_single_quarter_reason_for_the_bar() {
    let mut company = Company::new();
    for value in &mut company.values {
        if value.input.period_type == PeriodType::Quarter {
            value.input.currency = None;
        }
    }
    let figures = company.with_closes(&[close(HISTORICAL, HISTORICAL, dec!(80), "SEK")]);
    both_missing(
        bar(&figures, HISTORICAL),
        Reason::new("quarter_currency_missing"),
    );
    assert_eq!(figures.pe, Figure::unavailable("too_few_quarters"));
    assert_eq!(figures.ps, Figure::unavailable("too_few_quarters"));
}

#[test]
fn loss_affects_only_pe_and_non_positive_sales_exclude_ps() {
    let mut company = Company::new();
    company.metric(HISTORICAL, Metric::DilutedEps).input.value = dec!(-2);
    company
        .metric(HISTORICAL, Metric::DilutedNetIncome)
        .input
        .value = dec!(-200);
    let valuation = company.historical();
    assert_eq!(valuation.pe, Figure::unavailable("loss_quarter"));
    assert_eq!(valuation.ps, complete(dec!(2)));

    for sales in [Decimal::ZERO, dec!(-1000)] {
        company.metric(HISTORICAL, Metric::Revenue).input.value = sales;
        assert_eq!(
            company.historical().ps,
            Figure::unavailable("non_positive_revenue")
        );
    }
}

#[test]
fn derived_eps_is_approximate() {
    let mut company = Company::new();
    company.remove_metric(HISTORICAL, Metric::DilutedEps);
    let valuation = company.historical();
    assert_eq!(
        valuation.pe,
        Figure::available(dec!(10), vec![Reason::new("eps_derived_from_net_income")])
    );
    assert_eq!(valuation.ps, complete(dec!(2)));
}

#[test]
fn single_quarter_eps_disagreement_warns_or_excludes_both_ratios() {
    let mut company = Company::new();
    let closes = [close(HISTORICAL, HISTORICAL, dec!(88), "SEK")];
    company.metric(HISTORICAL, Metric::DilutedEps).input.value = dec!(2.2);
    let figures = company.with_closes(&closes);
    let valuation = bar(&figures, HISTORICAL);
    // (2.20 − 2.00 − 0.02) / 2.00 = 9%; P/E = 88 / 8.8 and P/S = 8800 / 4000.
    let warning = Reason::detail("figures_disagree", "9.0%");
    assert_eq!(
        valuation.pe,
        Figure::available(dec!(10), vec![warning.clone()])
    );
    assert_eq!(valuation.ps, Figure::available(dec!(2.2), vec![warning]));

    company.metric(HISTORICAL, Metric::DilutedEps).input.value = dec!(2.5);
    both_missing(
        &company.historical(),
        Reason::detail("figures_inconsistent", "24.0%"),
    );
}

#[test]
fn reported_eps_keeps_its_certainty_without_net_income_or_shares() {
    for (metric, expected_ps) in [
        (Metric::DilutedNetIncome, complete(dec!(2))),
        (
            Metric::DilutedShares,
            Figure::unavailable("quarter_shares_missing"),
        ),
    ] {
        let mut company = Company::new();
        company.remove_metric(HISTORICAL, metric);
        let valuation = company.historical();
        assert_eq!(valuation.pe, complete(dec!(10)));
        assert_eq!(valuation.ps, expected_ps);
    }
}

#[test]
fn missing_close_and_weekday_tolerance_have_distinct_outcomes() {
    let company = Company::new();
    let figures = company.with_closes(&[QuarterEndClose {
        period_end: date(HISTORICAL),
        close: None,
    }]);
    let valuation = bar(&figures, HISTORICAL);
    both_missing(valuation, Reason::new("quarter_close_missing"));
    assert!(valuation.price.is_none());

    let figures = company.with_closes(&[]);
    both_missing(
        bar(&figures, HISTORICAL),
        Reason::new("quarter_close_missing"),
    );
    let now = figures.latest_quarter_now.unwrap().valuation;
    assert_eq!(now.pe, complete(dec!(20)));
    assert_eq!(now.ps, complete(dec!(4)));

    // June 23 to Tuesday June 30 spans five weekdays. June 22 spans six.
    let figures = company.with_closes(&[close(HISTORICAL, "2026-06-23", dec!(80), "SEK")]);
    assert_eq!(bar(&figures, HISTORICAL).pe, complete(dec!(10)));
    assert_eq!(bar(&figures, HISTORICAL).ps, complete(dec!(2)));
    let figures = company.with_closes(&[close(HISTORICAL, "2026-06-22", dec!(80), "SEK")]);
    let valuation = bar(&figures, HISTORICAL);
    both_missing(
        valuation,
        Reason::detail("quarter_close_too_old", "2026-06-22"),
    );
    assert_eq!(valuation.price.as_ref().unwrap().date, date("2026-06-22"));
}

#[test]
fn friday_close_values_a_saturday_quarter_end() {
    let mut company = Company::new();
    let saturday = "2026-10-03";
    for value in company
        .values
        .iter_mut()
        .filter(|v| v.input.period_end == date(LATEST))
    {
        value.input.period_end = date(saturday);
    }
    let figures = company.with_closes(&[close(saturday, "2026-10-02", dec!(80), "SEK")]);
    let valuation = bar(&figures, saturday);
    assert_eq!(valuation.pe, complete(dec!(10)));
    assert_eq!(valuation.ps, complete(dec!(2)));
}

#[test]
fn close_split_gate_uses_fetch_date_source_and_the_close_to_today_interval() {
    for (close_day, split, fetched, adjusts, usable) in [
        (HISTORICAL, "2026-07-15", "2026-07-16", true, true),
        (HISTORICAL, "2026-07-15", "2026-07-15", true, false),
        (HISTORICAL, "2026-07-15", "2026-07-16", false, false),
        (HISTORICAL, "2026-06-29", "2026-06-30", false, true),
        (HISTORICAL, HISTORICAL, "2026-06-30", false, true),
        ("2026-06-29", HISTORICAL, "2026-06-30", false, false),
        (HISTORICAL, "2026-11-04", "2026-11-04", true, false),
        (HISTORICAL, "2026-11-05", "2026-11-04", false, true),
    ] {
        let mut company = Company::new();
        company.splits.push(date(split));
        let mut entry = close(HISTORICAL, close_day, dec!(80), "SEK");
        let located = entry.close.as_mut().unwrap();
        located.fetched_on = date(fetched);
        located.split_adjusted_at_fetch = adjusts;
        let figures = company.with_closes(&[entry]);
        let valuation = bar(&figures, HISTORICAL);
        if usable {
            assert_eq!(
                valuation.pe,
                complete(dec!(10)),
                "split {split}, fetch {fetched}"
            );
            assert_eq!(valuation.ps, complete(dec!(2)));
        } else {
            both_missing(valuation, Reason::detail("split_since_close", split));
        }
    }
}

#[test]
fn historical_ratios_reject_each_per_share_input_fetched_before_a_later_split() {
    for (metric, pe, ps) in [
        (
            Metric::DilutedEps,
            Figure::unavailable("split_since_report"),
            complete(dec!(2)),
        ),
        (
            Metric::DilutedShares,
            complete(dec!(10)),
            Figure::unavailable("split_since_report"),
        ),
    ] {
        let mut company = Company::new();
        company.splits.push(date("2026-07-15"));
        company.metric(HISTORICAL, metric).fetched_on = date("2026-07-10");
        let valuation = company.historical();
        assert_eq!(valuation.pe, pe);
        assert_eq!(valuation.ps, ps);
    }
}

#[test]
fn a_split_after_the_headline_price_excludes_pre_split_inputs_only_from_historical_ratios() {
    let mut company = Company::new();
    company.price.date = date("2026-10-30");
    for value in &mut company.values {
        if matches!(
            value.input.metric,
            Metric::DilutedEps | Metric::DilutedShares
        ) {
            value.fetched_on = date("2026-10-30");
        }
    }
    let baseline = company.with_closes(&[]);

    company.splits.push(date("2026-11-02"));
    let figures = company.with_closes(&[close(HISTORICAL, HISTORICAL, dec!(80), "SEK")]);
    both_missing(bar(&figures, HISTORICAL), Reason::new("split_since_report"));
    assert_eq!(figures.pe, complete(dec!(20))); // 160 / 8
    assert_eq!(figures.ps, complete(dec!(6.4))); // 160 × 200 / 5000
    assert_eq!(figures.pe, baseline.pe);
    assert_eq!(figures.ps, baseline.ps);
    for (quarter, before) in figures.quarters.iter().zip(&baseline.quarters) {
        assert_eq!(quarter.eps, complete(dec!(2)));
        assert_eq!(quarter.eps, before.eps);
    }
    assert_eq!(figures.latest_quarter_now, baseline.latest_quarter_now);
    let now = figures.latest_quarter_now.unwrap().valuation;
    assert_eq!(now.pe, complete(dec!(20)));
    assert_eq!(now.ps, complete(dec!(4)));
}

#[test]
fn bar_fx_uses_the_close_date_and_exposes_the_component_dates() {
    let mut company = Company::new();
    company.currency(HISTORICAL, "EUR");
    company.fx = vec![
        rate("EUR", "2026-06-23", dec!(10)),
        rate("EUR", HISTORICAL, dec!(20)),
    ];
    let figures = company.with_closes(&[close(HISTORICAL, "2026-06-29", dec!(80), "SEK")]);
    let valuation = bar(&figures, HISTORICAL);
    assert_eq!(valuation.pe, complete(dec!(1))); // 80 / (2 × 4 × 10)
    assert_eq!(valuation.ps, complete(dec!(0.2))); // 80 × 100 / (1000 × 4 × 10)
    assert_eq!(
        valuation.fx_conversion,
        Some(FxConversion {
            from: "EUR".into(),
            to: "SEK".into(),
            rate: dec!(10),
            date: date("2026-06-29"),
            from_rate_date: date("2026-06-23"),
            to_rate_date: date("2026-06-29"),
        })
    );
}

#[test]
fn either_fx_component_can_be_too_old_against_the_quarter_end() {
    let mut company = Company::new();
    company.currency(HISTORICAL, "EUR");
    for (from_day, to_day, stale_currency) in [
        ("2026-06-22", "2026-06-23", "EUR"),
        ("2026-06-23", "2026-06-22", "USD"),
    ] {
        company.fx = vec![
            rate("EUR", from_day, dec!(10)),
            rate("USD", to_day, dec!(5)),
        ];
        let figures = company.with_closes(&[close(HISTORICAL, "2026-06-29", dec!(80), "USD")]);
        let valuation = bar(&figures, HISTORICAL);
        both_missing(
            valuation,
            Reason::detail("quarter_fx_too_old", format!("{stale_currency} 2026-06-22")),
        );
        assert!(valuation.fx_conversion.is_none());
    }
}

#[test]
fn cached_fx_does_not_make_a_non_ecb_currency_usable() {
    let mut company = Company::new();
    company.currency(HISTORICAL, "XYZ");
    company.fx = vec![rate("XYZ", HISTORICAL, dec!(10))];
    both_missing(
        &company.historical(),
        Reason::detail("fx_unavailable", "XYZ"),
    );
}

#[test]
fn all_bars_require_an_established_share_basis() {
    let mut company = Company::new();
    let closes: Vec<_> = card_quarter_ends(&company.values)
        .into_iter()
        .map(|day| {
            let day = day.to_string();
            close(&day, &day, dec!(80), "SEK")
        })
        .collect();
    company.values[0].input.value = dec!(64000); // 64000 / (160 × 200) = 2.
    let figures = company.with_closes(&closes);
    for quarter in &figures.quarters {
        both_missing(
            quarter.valuation.as_ref().unwrap(),
            Reason::detail("listing_unit_mismatch", "2"),
        );
    }

    company.evidence_price = None;
    let figures = company.with_closes(&closes);
    for quarter in &figures.quarters {
        both_missing(
            quarter.valuation.as_ref().unwrap(),
            Reason::new("share_basis_unverified"),
        );
    }
}

#[test]
fn blocked_source_figures_are_reused_for_every_bar_and_now() {
    let mut company = Company::new();
    let closes = [close(HISTORICAL, HISTORICAL, dec!(80), "SEK")];
    company.source.classification = Classification::Fund;
    let figures = company.with_closes(&closes);
    assert_eq!(figures.pe.certainty, Certainty::NotApplicable);
    assert_eq!(figures.pe.value, None);
    assert_eq!(figures.pe.reasons, vec![Reason::new("fund_or_etf")]);
    for valuation in figures
        .quarters
        .iter()
        .map(|q| q.valuation.as_ref().unwrap())
        .chain(figures.latest_quarter_now.iter().map(|now| &now.valuation))
    {
        assert_eq!(valuation.pe, figures.pe);
        assert_eq!(valuation.ps, figures.ps);
    }
    company.source.classification = Classification::Equity;
    company.source.awaiting_figures = true;
    let figures = company.with_closes(&closes);
    both_missing(bar(&figures, HISTORICAL), Reason::new("awaiting_figures"));
    both_missing(
        &figures.latest_quarter_now.unwrap().valuation,
        Reason::new("awaiting_figures"),
    );
}

#[test]
fn implausible_bounds_apply_to_each_bar_ratio() {
    let company = Company::new();
    let figures = company.with_closes(&[close(HISTORICAL, HISTORICAL, dec!(1), "SEK")]);
    // P/E = 1 / 8 = 0.125 and P/S = 100 / 4000 = 0.025.
    both_missing(bar(&figures, HISTORICAL), Reason::new("implausible_ratio"));
}

#[test]
fn now_uses_the_headline_price_and_the_latest_quarters_own_shares() {
    let mut company = Company::new();
    company.metric(LATEST, Metric::DilutedEps).input.value = dec!(4);
    company.metric(LATEST, Metric::DilutedNetIncome).input.value = dec!(800);
    let closes = [close(LATEST, LATEST, dec!(80), "SEK")];
    let figures = company.with_closes(&closes);
    assert_eq!(bar(&figures, LATEST).pe, complete(dec!(5)));
    let now = figures.latest_quarter_now.unwrap();
    assert_eq!(now.period_end, date(LATEST));
    assert_eq!(now.valuation.price.as_ref(), Some(&company.price));
    assert_eq!(now.valuation.pe, complete(dec!(10))); // 160 / (4 × 4)
    assert_eq!(now.valuation.ps, complete(dec!(4))); // 160 × 200 / (2000 × 4)

    company.remove_metric(LATEST, Metric::DilutedShares);
    company.values[0].input.value = dec!(16000); // Establish basis with the prior 100 shares.
    let figures = company.with_closes(&closes);
    assert_eq!(figures.ps, complete(dec!(3.2))); // 160 × 100 / 5000
    let now = figures.latest_quarter_now.unwrap().valuation;
    assert_eq!(now.pe, complete(dec!(10)));
    assert_eq!(now.ps, Figure::unavailable("quarter_shares_missing"));
}

#[test]
fn now_uses_the_headline_split_gate_and_requires_a_headline_price() {
    let mut company = Company::new();
    company.splits.push(date("2026-10-15"));
    company.values[0].input.period_end = date("2026-10-10");
    company.evidence_price.as_mut().unwrap().date = date("2026-10-10");
    let figures = company.with_closes(&[]);
    let now = figures.latest_quarter_now.unwrap();
    both_missing(&now.valuation, Reason::new("split_since_report"));

    let mut inputs = company.inputs(&[]);
    inputs.price = None;
    let now = compute_card(&inputs).latest_quarter_now.unwrap();
    both_missing(&now.valuation, Reason::new("price_unavailable"));
    assert!(now.valuation.price.is_none());
}

#[test]
fn now_warns_about_current_freshness_while_historical_values_stay_complete() {
    let mut company = Company::new();
    company.price.stale = true;
    company.next_report = Some(ReportExpectation {
        date: date("2026-10-10"),
        basis: EstimateBasis::CompanyAnnounced,
    });
    company.source.unreachable = true;
    company.source.last_success = Some(date("2026-10-20"));
    let figures = company.with_closes(&[close(LATEST, LATEST, dec!(80), "SEK")]);
    assert_eq!(bar(&figures, LATEST).pe, complete(dec!(10)));
    assert_eq!(bar(&figures, LATEST).ps, complete(dec!(2)));
    let now = figures.latest_quarter_now.unwrap().valuation;
    let warnings = vec![
        Reason::new("price_stale"),
        Reason::new("newer_report_expected"),
        Reason::detail("source_unreachable", "2026-10-20"),
    ];
    assert_eq!(now.pe, Figure::available(dec!(20), warnings.clone()));
    assert_eq!(now.ps, Figure::available(dec!(4), warnings));
}

#[test]
fn now_excludes_a_quarter_older_than_200_days_and_is_absent_without_quarters() {
    let mut company = Company::new();
    company.today = date("2027-05-01");
    company.price.date = company.today;
    company.evidence_price.as_mut().unwrap().date = company.today;
    company.values[0].input.period_end = company.today;
    let figures = company.with_closes(&[close(LATEST, LATEST, dec!(80), "SEK")]);
    assert_eq!(bar(&figures, LATEST).pe, complete(dec!(10)));
    assert_eq!(bar(&figures, LATEST).ps, complete(dec!(2)));
    let now = figures.latest_quarter_now.unwrap();
    both_missing(&now.valuation, Reason::new("latest_quarter_too_old"));

    company
        .values
        .retain(|v| v.input.period_type == PeriodType::Evidence);
    assert!(company.with_closes(&[]).latest_quarter_now.is_none());
}

#[test]
fn now_survives_a_window_currency_change_and_a_conflicted_quarter_stays_unavailable() {
    let mut company = Company::new();
    company.currency(HISTORICAL, "EUR");
    company.currency(LATEST, "EUR");
    company.fx = vec![
        rate("EUR", HISTORICAL, dec!(10)),
        rate("EUR", "2026-11-04", dec!(10)),
    ];
    let conflict = "2026-03-31";
    let closes = [
        close(HISTORICAL, HISTORICAL, dec!(80), "SEK"),
        close(conflict, conflict, dec!(80), "SEK"),
    ];
    let figures = company.with_closes(&closes);
    assert_eq!(figures.pe, Figure::unavailable("report_currency_changed"));
    assert_eq!(figures.ps, Figure::unavailable("report_currency_changed"));
    assert_eq!(bar(&figures, HISTORICAL).pe, complete(dec!(1)));
    assert_eq!(bar(&figures, conflict).pe, complete(dec!(10)));
    let now = figures.latest_quarter_now.unwrap().valuation;
    assert_eq!(now.pe, complete(dec!(2))); // 160 / (2 × 4 × 10)
    assert_eq!(now.ps, complete(dec!(0.4))); // 160 × 200 / (2000 × 4 × 10)

    company.metric(conflict, Metric::Revenue).input.currency = Some("EUR".into());
    let figures = company.with_closes(&closes);
    both_missing(
        bar(&figures, conflict),
        Reason::new("report_currency_changed"),
    );
    company.metric(LATEST, Metric::Revenue).input.currency = Some("SEK".into());
    both_missing(
        &company
            .with_closes(&closes)
            .latest_quarter_now
            .unwrap()
            .valuation,
        Reason::new("report_currency_changed"),
    );
}

#[test]
fn card_window_counts_missing_slots_and_leaves_the_full_grid_and_sales_growth_intact() {
    let mut company = Company::new();
    let missing = "2025-12-31";
    company
        .values
        .retain(|v| v.input.period_end != date(missing));
    for end in [
        "2024-03-31",
        "2024-06-30",
        "2024-09-30",
        "2024-12-31",
        "2025-03-31",
        "2025-06-30",
    ] {
        company.add_quarter(end);
    }
    let expected = [
        "2024-12-31",
        "2025-03-31",
        "2025-06-30",
        "2025-09-30",
        missing,
        "2026-03-31",
        HISTORICAL,
        LATEST,
    ];
    assert_eq!(card_quarter_ends(&company.values), expected.map(date));
    let closes = expected.map(|end| close(end, end, dec!(80), "SEK"));
    let baseline = company.with_closes(&[]);
    let figures = company.with_closes(&closes);
    assert_eq!(figures.quarters.len(), 11);
    assert!(figures.quarters[..3].iter().all(|q| q.valuation.is_none()));
    for end in expected {
        let valuation = bar(&figures, end);
        if end == missing {
            both_missing(valuation, Reason::new("quarter_missing"));
        } else {
            assert_eq!(valuation.pe, complete(dec!(10)));
            assert_eq!(valuation.ps, complete(dec!(2)));
        }
    }
    assert_eq!(figures.sales_growth, complete(dec!(1))); // 2000 / 1000 − 1
    assert_eq!(figures.sales_growth, baseline.sales_growth);
}

#[test]
fn card_valuation_leaves_headline_and_holdings_outputs_identical() {
    let mut company = Company::new();
    for end in ["2025-09-30", "2025-12-31", "2026-03-31", HISTORICAL, LATEST] {
        company.currency(end, "EUR");
    }
    company.metric(LATEST, Metric::DilutedEps).input.value = dec!(3.02);
    company.price.close = dec!(180.4);
    company.fx = vec![
        rate("EUR", HISTORICAL, dec!(8)),
        rate("EUR", "2026-11-04", dec!(10)),
    ];
    let closes = [close(HISTORICAL, HISTORICAL, dec!(80), "SEK")];
    let baseline = compute(&company.inputs(&closes));
    let figures = company.with_closes(&closes);
    let warning = Reason::detail("figures_disagree", "12.5%"); // (1.02 − 0.02) / 8
    assert_eq!(
        figures.pe,
        Figure::available(dec!(2), vec![warning.clone()])
    ); // 180.4 / (9.02 × 10)
    assert_eq!(figures.ps, Figure::available(dec!(0.7216), vec![warning])); // 180.4 × 200 / (5000 × 10)
    assert_eq!(figures.pe, baseline.pe);
    assert_eq!(figures.ps, baseline.ps);
    assert_eq!(figures.profit_margin, baseline.profit_margin);
    assert_eq!(figures.sales_growth, baseline.sales_growth);
    assert_eq!(figures.fx_conversion, baseline.fx_conversion);
    assert_eq!(figures.fx_conversion.unwrap().rate, dec!(10));
    assert_eq!(figures.share_basis, baseline.share_basis);
    assert_eq!(figures.share_basis.state, ShareBasisState::Established);
    assert_eq!(figures.eps_consistency, baseline.eps_consistency);
    assert_eq!(figures.eps_consistency.gap_percent, Some(dec!(12.5)));
    assert!(baseline.latest_quarter_now.is_none());
    assert!(baseline.quarters.iter().all(|q| q.valuation.is_none()));

    let holdings = compute_holdings(&company.inputs(&closes));
    assert_eq!(holdings, compute_holdings(&company.inputs(&[])));
    assert!(holdings.latest_quarter_now.is_none());
    assert!(holdings.quarters.iter().all(|q| q.valuation.is_none()));
}
