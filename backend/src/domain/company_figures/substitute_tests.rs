//! Ratios from the figures Yahoo still sends. The answers are recorded public data;
//! prices and rates are rounded market values, and the expected ratios were
//! calculated outside the app.
use super::*;
use crate::{
    domain::{
        fundamentals::{Metric, PeriodType},
        ProviderCode,
    },
    providers::yahoo_fundamentals::YahooFundamentalsClient,
};

fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}
fn quarter_end() -> NaiveDate {
    date("2026-09-30")
}

struct Company {
    values: Vec<ReportedValue>,
    price: Price,
    closes: Vec<QuarterEndClose>,
    fx: Vec<FxRate>,
    splits: Vec<NaiveDate>,
    today: NaiveDate,
}

fn read(file: &str) -> Vec<FundamentalValue> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fundamentals")
        .join(file);
    YahooFundamentalsClient::parse_response(&std::fs::read_to_string(path).unwrap()).unwrap()
}

impl Company {
    fn withdrawn(symbol: &str, price: Decimal, quarter_close: Decimal) -> Self {
        let today = date("2026-12-25");
        let usd = |date, close| Price {
            date,
            close,
            currency: "USD".into(),
            stale: false,
        };
        // One dollar at the quarter end, and ten kronor to the dollar throughout.
        let rates: Vec<_> = [
            ("USD", dec!(1)),
            ("EUR", dec!(0.88283)),
            ("CNY", dec!(6.7045)),
            ("JPY", dec!(157.558)),
        ]
        .into_iter()
        .map(|(currency, per_dollar)| FxRate {
            currency: currency.into(),
            date: quarter_end(),
            sek_per_unit: dec!(10) / per_dollar,
        })
        .collect();
        Self {
            values: read(&format!("yahoo_timeseries_withdrawn_{symbol}.json"))
                .into_iter()
                .map(|input| ReportedValue {
                    input,
                    fetched_on: today,
                })
                .collect(),
            price: usd(today, price),
            closes: vec![QuarterEndClose {
                period_end: quarter_end(),
                close: Some(LocatedClose {
                    price: usd(quarter_end(), quarter_close),
                    provider: ProviderCode::new("yahoo"),
                    fetched_on: today,
                    split_adjusted_at_fetch: true,
                    fx: rates.clone(),
                }),
            }],
            fx: rates,
            splits: vec![],
            today,
        }
    }
    fn msft() -> Self {
        Self::withdrawn("msft", dec!(466.63), dec!(512.90))
    }
    fn run(&self) -> CompanyFigures {
        let source = SourceState {
            classification: Classification::Equity,
            status: LinkStatus::Usable,
            awaiting_figures: false,
            unreachable: false,
            last_success: None,
        };
        let input = Inputs {
            today: self.today,
            values: &self.values,
            splits: &self.splits,
            price: Some(&self.price),
            quarter_closes: &self.closes,
            evidence_price: Some(&self.price),
            fx: &self.fx,
            source: &source,
            next_report: None,
        };
        let card = compute_card(&input);
        let holdings = compute_holdings(&input);
        assert_eq!((&card.pe, &card.ps), (&holdings.pe, &holdings.ps));
        card
    }
    fn set(&mut self, metric: Metric, period_type: PeriodType, end: &str, value: Decimal) {
        self.values.retain(|v| {
            v.input.metric != metric
                || v.input.period_end != date(end)
                || v.input.period_type != period_type
        });
        self.values.push(ReportedValue {
            input: FundamentalValue {
                period_type,
                period_end: date(end),
                metric,
                value,
                currency: Some("USD".into()),
            },
            fetched_on: self.today,
        });
    }
    fn at(&self, metric: Metric, end: &str) -> Decimal {
        self.values
            .iter()
            .find(|v| {
                v.input.metric == metric
                    && v.input.period_end == date(end)
                    && !matches!(
                        v.input.period_type,
                        PeriodType::Annual | PeriodType::Trailing
                    )
            })
            .unwrap()
            .input
            .value
    }
}
fn codes(figure: &Figure) -> Vec<&'static str> {
    figure.reasons.iter().map(|r| r.code).collect()
}
fn near(figure: &Figure, expected: Decimal) {
    let value = figure.value.unwrap_or_else(|| panic!("{figure:?}"));
    assert!((value - expected).abs() < dec!(0.001), "{value} {expected}");
    assert_eq!(figure.certainty, Certainty::Approximate);
}
fn blank(company: &Company, code: &str) {
    let f = company.run();
    for figure in [&f.pe, &f.ps] {
        assert_eq!(figure.value, None, "{code}");
        assert_eq!(codes(figure), [code]);
    }
}

#[test]
fn one_to_one_listings_regain_approximate_ratios_without_the_withdrawn_series() {
    for (symbol, price, close, pe, ps, margin, growth) in [
        (
            "msft",
            dec!(466.63),
            dec!(512.90),
            dec!(24.3012),
            dec!(10.0035),
            dec!(0.4117),
            dec!(0.1880),
        ),
        (
            "sap",
            dec!(205.03),
            dec!(208.48),
            dec!(26.1159),
            dec!(5.3043),
            dec!(0.2042),
            dec!(0.1316),
        ),
        (
            "jpm",
            dec!(311.5),
            dec!(330.83),
            dec!(12.8910),
            dec!(4.1642),
            dec!(0.3248),
            dec!(0.0806),
        ),
    ] {
        let f = Company::withdrawn(symbol, price, close).run();
        assert_eq!(
            f.share_basis.state,
            ShareBasisState::Established,
            "{symbol}"
        );
        assert_eq!(f.share_basis.evidence_date, Some(quarter_end()));
        near(&f.pe, pe);
        near(&f.ps, ps);
        near(&f.profit_margin, margin);
        near(&f.sales_growth, growth);
        assert_eq!(codes(&f.pe), ["share_count_undiluted"]);
        assert_eq!(
            codes(&f.ps),
            ["share_count_undiluted", "sales_from_operating_revenue"]
        );
        // The bar and the latest-quarter figures use the same evidence.
        let bar = f.quarters.last().unwrap().valuation.as_ref().unwrap();
        assert!(bar.pe.value.is_some(), "{:?}", bar.pe);
        assert!(f.latest_quarter_now.unwrap().valuation.ps.value.is_some());
    }
}

#[test]
fn receipts_for_several_shares_stay_blank_with_an_approximate_ratio() {
    for (symbol, price, close, ratio) in [
        ("baba", dec!(85.29), dec!(107.54), dec!(0.125)),
        ("tm", dec!(221.43), dec!(183.10), dec!(0.1)),
        // Built from a one-to-one company: each receipt stands for five shares.
        ("msft", dec!(2333.15), dec!(2564.50), dec!(0.2)),
    ] {
        let company = Company::withdrawn(symbol, price, close);
        blank(&company, "listing_unit_mismatch_estimated");
        let f = company.run();
        assert_eq!(f.share_basis.state, ShareBasisState::ListingUnitMismatch);
        assert_eq!(f.share_basis.ratio, Some(ratio), "{symbol}");
        let bar = f.quarters.last().unwrap().valuation.as_ref().unwrap();
        assert_eq!((bar.pe.value, bar.ps.value), (None, None));
        assert!(f.profit_margin.value.is_some());
    }
}

#[test]
fn every_unusable_input_keeps_the_ratios_blank_with_its_own_reason() {
    type Damage = fn(&mut Company);
    let cases: [(&str, Damage); 11] = [
        ("unit_equity_not_positive", |c| {
            c.set(
                Metric::CommonEquity,
                PeriodType::Evidence,
                "2026-06-30",
                dec!(-5),
            )
        }),
        ("unit_equity_not_positive", |c| {
            c.set(
                Metric::PriceToBook,
                PeriodType::Evidence,
                "2026-09-30",
                dec!(-5),
            )
        }),
        ("unit_equity_missing", |c| {
            c.values.retain(|v| {
                v.input.metric != Metric::CommonEquity || v.input.period_end != date("2026-06-30")
            })
        }),
        ("share_basis_unverified", |c| {
            c.values.retain(|v| {
                v.input.metric != Metric::PriceToBook || v.input.period_end != quarter_end()
            })
        }),
        ("unit_close_missing", |c| c.closes.clear()),
        ("unit_close_missing", |c| {
            c.closes[0].close.as_mut().unwrap().price.date = date("2026-09-22")
        }),
        ("unit_ratio_unclear", |c| {
            c.closes[0].close.as_mut().unwrap().price.close *= dec!(1.08)
        }),
        ("unit_ratio_unclear", |c| {
            c.closes[0].close.as_mut().unwrap().price.close *= dec!(0.93)
        }),
        ("unit_ratio_unclear", |c| {
            c.set(
                Metric::PriceToBook,
                PeriodType::Evidence,
                "2026-09-30",
                Decimal::MAX,
            )
        }),
        // A split after the price date reaches the unit check, not the split rule.
        ("unit_split_since_quarter", |c| {
            c.price.date = date("2026-12-20");
            c.splits = vec![date("2026-12-22")];
        }),
        ("split_since_report", |c| {
            c.splits = vec![date("2026-12-22")]
        }),
    ];
    for (code, damage) in cases {
        let mut company = Company::msft();
        damage(&mut company);
        blank(&company, code);
    }
    for damage in [
        (|c: &mut Company| c.closes[0].close.as_mut().unwrap().fx.clear()) as Damage,
        |c| {
            for rate in &mut c.closes[0].close.as_mut().unwrap().fx {
                rate.date = date("2026-09-22");
            }
        },
    ] {
        let mut company = Company::withdrawn("sap", dec!(205.03), dec!(208.48));
        damage(&mut company);
        blank(&company, "unit_rate_missing");
    }
    let mut old = Company::msft();
    old.today = quarter_end() + chrono::Duration::days(201);
    old.price.date = old.today;
    blank(&old, "latest_quarter_too_old");
    assert_eq!(old.run().share_basis.gap, Some("unit_quarter_too_old"));
}

#[test]
fn the_accepted_band_is_narrow() {
    // The recorded answer implies 1.0 times this close, within a few tenths of a percent.
    for (factor, state) in [
        (dec!(1.04), ShareBasisState::Established),
        (dec!(0.96), ShareBasisState::Established),
        (dec!(1.07), ShareBasisState::Unverified),
        (dec!(0.93), ShareBasisState::Unverified),
    ] {
        let mut company = Company::msft();
        let close = &mut company.closes[0].close.as_mut().unwrap().price.close;
        *close *= factor;
        assert_eq!(company.run().share_basis.state, state, "{factor}");
    }
}

const ENDS: [&str; 5] = [
    "2025-09-30",
    "2025-12-31",
    "2026-03-31",
    "2026-06-30",
    "2026-09-30",
];

#[test]
fn a_window_never_mixes_measures_and_a_bar_chooses_for_itself() {
    // The first three quarters still have the old series. Their diluted earnings and
    // total revenue are deliberately far from the substitutes.
    let mut company = Company::msft();
    for end in &ENDS[..3] {
        let shares = company.at(Metric::OrdinaryShares, end) * dec!(1.1);
        let income = company.at(Metric::DilutedNetIncome, end);
        let revenue = company.at(Metric::OperatingRevenue, end) * dec!(1.5);
        company.set(Metric::DilutedShares, PeriodType::Quarter, end, shares);
        company.set(
            Metric::DilutedEps,
            PeriodType::Quarter,
            end,
            income / shares,
        );
        company.set(Metric::Revenue, PeriodType::Quarter, end, revenue);
    }
    let substitutes = Company::msft().run();
    let mixed = company.run();
    assert_eq!(mixed.pe, substitutes.pe);
    assert_eq!(mixed.ps, substitutes.ps);
    assert_eq!(mixed.profit_margin, substitutes.profit_margin);
    assert_eq!(mixed.sales_growth, substitutes.sales_growth);
    let shown = |f: &CompanyFigures, i: usize| one_measure([&f.quarters[i]]).remove(0);
    assert_eq!(shown(&mixed, 0).share_measure, ShareMeasure::Diluted);
    assert_eq!(shown(&mixed, 0).sales.certainty, Certainty::Complete);
    assert_eq!(shown(&mixed, 4).share_measure, ShareMeasure::Ordinary);
    assert_eq!(shown(&mixed, 4).sales.certainty, Certainty::Approximate);
}

fn restore_old_series(company: &mut Company, dilution: Decimal) {
    for end in ENDS {
        let shares = company.at(Metric::OrdinaryShares, end) * dilution;
        let income = company.at(Metric::DilutedNetIncome, end);
        let revenue = company.at(Metric::OperatingRevenue, end);
        company.set(Metric::DilutedShares, PeriodType::Quarter, end, shares);
        company.set(
            Metric::DilutedEps,
            PeriodType::Quarter,
            end,
            income / shares,
        );
        company.set(Metric::Revenue, PeriodType::Quarter, end, revenue);
    }
}

#[test]
fn figures_are_exact_again_when_the_old_series_are_complete() {
    let mut company = Company::msft();
    restore_old_series(&mut company, dec!(1.01));
    // Verified through the ordinary count of the same quarter.
    let f = company.run();
    assert_eq!(f.share_basis.state, ShareBasisState::Established);
    for figure in [&f.pe, &f.ps, &f.profit_margin, &f.sales_growth] {
        assert_eq!(figure.certainty, Certainty::Complete, "{figure:?}");
    }
    // A returned market value decides alone, even against price-to-book.
    let cap = company.price.close * company.at(Metric::OrdinaryShares, "2026-09-30");
    company.set(Metric::MarketCap, PeriodType::Evidence, "2026-12-24", cap);
    company.price.date = date("2026-12-24");
    company.closes.clear();
    let pe = company.run().pe;
    assert_eq!(pe.certainty, Certainty::Complete, "{pe:?}");
}

#[test]
fn a_check_of_one_share_measure_never_approves_the_other() {
    // Diluted shares count receipts, ordinary shares the five shares behind each.
    let receipts = |c: &Company| c.at(Metric::OrdinaryShares, "2026-09-30") / dec!(5);
    // Ordinary shares are verified, the window uses diluted ones.
    let mut company = Company::msft();
    restore_old_series(&mut company, dec!(0.2));
    blank(&company, "unit_share_counts_differ");

    // A market value verifies the diluted count, the window uses ordinary shares.
    let mut company = Company::msft();
    let count = receipts(&company);
    company.set(
        Metric::DilutedShares,
        PeriodType::Quarter,
        "2026-09-30",
        count,
    );
    company.price.date = date("2026-12-24");
    let cap = company.price.close * count;
    company.set(Metric::MarketCap, PeriodType::Evidence, "2026-12-24", cap);
    blank(&company, "listing_unit_mismatch");
}

#[test]
fn a_severe_disagreement_among_old_quarters_still_blocks_the_ratios() {
    let mut company = Company::msft();
    restore_old_series(&mut company, dec!(1));
    for end in ENDS {
        let eps = company.at(Metric::DilutedEps, end);
        company.set(Metric::DilutedEps, PeriodType::Quarter, end, eps * dec!(2));
    }
    // The newest quarter lost its diluted figures, so the window uses ordinary shares.
    company.values.retain(|v| {
        !(matches!(v.input.metric, Metric::DilutedEps | Metric::DilutedShares)
            && v.input.period_end == quarter_end())
    });
    let f = company.run();
    assert_eq!(f.eps_consistency.state, EpsConsistencyState::Inconsistent);
    assert_eq!(codes(&f.pe), ["figures_inconsistent"]);
}

#[test]
fn a_market_value_decides_for_thirty_days_and_then_gives_way_to_the_quarter_end_check() {
    // A stored value that contradicts the listing shows which evidence was used.
    let with_market_value = |day: &str| {
        let mut company = Company::msft();
        let shares = company.at(Metric::OrdinaryShares, "2026-09-30");
        let cap = company.price.close * shares / dec!(5);
        company.price.date = date(day);
        company.set(Metric::MarketCap, PeriodType::Evidence, day, cap);
        company
    };
    let recent = with_market_value("2026-11-25");
    blank(&recent, "listing_unit_mismatch");
    assert_eq!(
        book_check_quarter(recent.values.iter().map(|v| &v.input), recent.today),
        None
    );
    let old = with_market_value("2026-11-24");
    near(&old.run().pe, dec!(24.3012));
    assert_eq!(
        book_check_quarter(old.values.iter().map(|v| &v.input), old.today),
        Some(quarter_end())
    );
}

fn with_every_close(mut company: Company) -> Company {
    let latest = company.closes[0].clone();
    company.closes = ENDS
        .iter()
        .map(|end| {
            let mut close = latest.clone();
            close.period_end = date(end);
            if let Some(located) = close.close.as_mut() {
                located.price.date = date(end);
            }
            close
        })
        .collect();
    company
}

#[test]
fn one_quarter_counted_in_another_unit_blocks_every_calculation_that_uses_it() {
    let mut company = with_every_close(Company::msft());
    restore_old_series(&mut company, dec!(1));
    let bar = |f: &CompanyFigures, i: usize| f.quarters[i].valuation.clone().unwrap();
    assert!(company.run().pe.value.is_some());
    assert!(bar(&company.run(), 2).pe.value.is_some());
    // Reported earnings per share follow the count, so they do not reveal it.
    let count = company.at(Metric::DilutedShares, ENDS[2]) / dec!(5);
    let eps = company.at(Metric::DilutedEps, ENDS[2]) * dec!(5);
    company.set(Metric::DilutedShares, PeriodType::Quarter, ENDS[2], count);
    company.set(Metric::DilutedEps, PeriodType::Quarter, ENDS[2], eps);
    blank(&company, "unit_share_counts_differ");
    let f = company.run();
    for figure in [&bar(&f, 2).pe, &bar(&f, 2).ps] {
        assert_eq!(codes(figure), ["unit_share_counts_differ"]);
    }
    for figure in [&bar(&f, 3).pe, &bar(&f, 3).ps] {
        assert!(figure.value.is_some(), "{figure:?}");
    }
    // A quarter without its own pair cannot rely on contradictory neighbours.
    company.values.retain(|v| {
        v.input.metric != Metric::OrdinaryShares || v.input.period_end != date(ENDS[1])
    });
    assert_eq!(
        codes(&bar(&company.run(), 1).pe),
        ["unit_share_counts_differ"]
    );
}

#[test]
fn an_ordinary_count_that_jumps_is_not_used_across_the_jump() {
    let mut company = with_every_close(Company::msft());
    let count = company.at(Metric::OrdinaryShares, ENDS[1]) / dec!(1.5);
    company.set(Metric::OrdinaryShares, PeriodType::Quarter, ENDS[1], count);
    blank(&company, "unit_share_counts_differ");
    let f = company.run();
    let bar = |i: usize| f.quarters[i].valuation.clone().unwrap().ps;
    assert_eq!(codes(&bar(1)), ["unit_share_counts_differ"]);
    assert!(bar(2).value.is_some());
    for quarter in one_measure([&f.quarters[1], &f.quarters[4]]) {
        assert_eq!(codes(&quarter.eps), ["unit_share_counts_differ"]);
    }
}

#[test]
fn each_returning_series_alone_keeps_the_ratios() {
    let full = {
        let mut company = Company::msft();
        restore_old_series(&mut company, dec!(1.01));
        company
    };
    for metric in [Metric::DilutedEps, Metric::DilutedShares, Metric::Revenue] {
        let mut company = Company::msft();
        for end in ENDS {
            company.set(metric, PeriodType::Quarter, end, full.at(metric, end));
        }
        let f = company.run();
        for figure in [&f.pe, &f.ps] {
            assert!(figure.value.is_some(), "{metric:?} {figure:?}");
            assert_eq!(figure.certainty, Certainty::Approximate);
        }
    }
    let mut company = Company::msft();
    let cap = company.price.close * company.at(Metric::OrdinaryShares, "2026-09-30");
    company.price.date = date("2026-12-24");
    company.set(Metric::MarketCap, PeriodType::Evidence, "2026-12-24", cap);
    near(&company.run().pe, dec!(24.3012));
}

#[test]
fn a_large_buyback_or_issue_during_the_quarter_does_not_blank_the_ratios() {
    // Price-to-book rests on the share count known with the equity, one quarter back.
    for change in [dec!(0.85), dec!(0.93), dec!(1.08), dec!(1.17)] {
        let mut company = Company::msft();
        let count = company.at(Metric::OrdinaryShares, "2026-06-30") * change;
        company.set(
            Metric::OrdinaryShares,
            PeriodType::Quarter,
            "2026-09-30",
            count,
        );
        let f = company.run();
        assert_eq!(
            f.share_basis.state,
            ShareBasisState::Established,
            "{change}"
        );
        for figure in [&f.pe, &f.ps] {
            assert!(figure.value.is_some(), "{change} {figure:?}");
        }
    }
}

#[test]
fn the_checked_count_never_approves_a_latest_count_in_another_unit() {
    for (count, code) in [
        (Some(dec!(5)), "unit_share_counts_differ"),
        (Some(dec!(0.2)), "unit_share_counts_differ"),
        (Some(dec!(1.3)), "unit_share_counts_differ"),
        (None, "unit_share_count_missing"),
    ] {
        let mut company = Company::msft();
        let latest = company.at(Metric::OrdinaryShares, "2026-09-30");
        match count {
            Some(factor) => company.set(
                Metric::OrdinaryShares,
                PeriodType::Quarter,
                "2026-09-30",
                latest * factor,
            ),
            None => company.values.retain(|v| {
                v.input.metric != Metric::OrdinaryShares || v.input.period_end != quarter_end()
            }),
        }
        let f = company.run();
        assert_eq!(f.share_basis.gap, Some(code), "{count:?}");
        for figure in [&f.pe, &f.ps] {
            assert_eq!(figure.value, None, "{count:?} {figure:?}");
        }
    }
    // Without the earlier count there is nothing to check.
    let mut company = Company::msft();
    company.values.retain(|v| {
        v.input.metric != Metric::OrdinaryShares || v.input.period_end != date("2026-06-30")
    });
    assert_eq!(
        company.run().share_basis.gap,
        Some("unit_share_count_missing")
    );
    let inputs: Vec<_> = company.values.iter().map(|v| v.input.clone()).collect();
    assert_eq!(missing_inputs(&inputs, company.today), ["share_unit"]);
}

#[test]
fn the_recorded_answer_fits_the_earlier_count_almost_exactly() {
    // Both edges of the band lie where they would for exactly one unit.
    let mut company = Company::msft();
    for (factor, state) in [
        (dec!(1.052), ShareBasisState::Established),
        (dec!(1.053), ShareBasisState::Unverified),
        (dec!(0.953), ShareBasisState::Established),
        (dec!(0.952), ShareBasisState::Unverified),
    ] {
        company.closes = Company::msft().closes;
        let close = &mut company.closes[0].close.as_mut().unwrap().price.close;
        *close *= factor;
        assert_eq!(company.run().share_basis.state, state, "{factor}");
    }
}

#[test]
fn both_counts_changing_unit_in_the_latest_quarter_blocks_the_ratios() {
    // The two counts agree with each other, only the earlier quarter reveals the change.
    let mut company = Company::msft();
    restore_old_series(&mut company, dec!(1));
    let end = "2026-09-30";
    for metric in [Metric::OrdinaryShares, Metric::DilutedShares] {
        let count = company.at(metric, end) * dec!(5);
        company.set(metric, PeriodType::Quarter, end, count);
    }
    let eps = company.at(Metric::DilutedEps, end) / dec!(5);
    company.set(Metric::DilutedEps, PeriodType::Quarter, end, eps);
    blank(&company, "unit_share_counts_differ");
}

#[test]
fn equity_and_shares_must_describe_the_same_quarter_end() {
    for metric in [Metric::CommonEquity, Metric::OrdinaryShares] {
        let mut company = Company::msft();
        for v in &mut company.values {
            if v.input.metric == metric && v.input.period_end == date("2026-06-30") {
                v.input.period_end = date("2026-06-29");
            }
        }
        let f = company.run();
        assert_eq!(f.share_basis.state, ShareBasisState::Unverified);
        assert_eq!((f.pe.value, f.ps.value), (None, None), "{metric:?}");
        let inputs: Vec<_> = company.values.iter().map(|v| v.input.clone()).collect();
        assert_eq!(missing_inputs(&inputs, company.today), ["share_unit"]);
    }
}

#[test]
fn both_counts_in_another_unit_in_an_older_quarter_block_what_uses_it() {
    // Reported earnings follow the counts, and the counts agree with each other.
    let mut company = with_every_close(Company::msft());
    restore_old_series(&mut company, dec!(1));
    for (metric, factor) in [
        (Metric::OrdinaryShares, dec!(0.2)),
        (Metric::DilutedShares, dec!(0.2)),
        (Metric::DilutedEps, dec!(5)),
    ] {
        let value = company.at(metric, ENDS[2]) * factor;
        company.set(metric, PeriodType::Quarter, ENDS[2], value);
    }
    let bar = |c: &Company, i: usize| c.run().quarters[i].valuation.clone().unwrap().pe;
    blank(&company, "unit_share_counts_differ");
    assert_eq!(codes(&bar(&company, 2)), ["unit_share_counts_differ"]);
    assert!(bar(&company, 3).value.is_some());
    // The diluted count alone still contradicts the verified one.
    company.values.retain(|v| {
        v.input.metric != Metric::OrdinaryShares || v.input.period_end != date(ENDS[2])
    });
    blank(&company, "unit_share_counts_differ");
    assert_eq!(codes(&bar(&company, 2)), ["unit_share_counts_differ"]);
}

#[test]
fn an_answer_without_the_latest_ordinary_count_is_incomplete() {
    let missing = |c: &Company| {
        let inputs: Vec<_> = c.values.iter().map(|v| v.input.clone()).collect();
        missing_inputs(&inputs, c.today)
    };
    let mut company = Company::msft();
    let count = company.at(Metric::OrdinaryShares, "2026-09-30");
    company.set(
        Metric::DilutedShares,
        PeriodType::Quarter,
        "2026-09-30",
        count,
    );
    assert!(missing(&company).is_empty());
    company.values.retain(|v| {
        v.input.metric != Metric::OrdinaryShares || v.input.period_end != quarter_end()
    });
    assert_eq!(missing(&company), ["share_unit"]);
    // A new listing has no earlier quarter to send.
    let mut listing = Company::msft();
    listing
        .values
        .retain(|v| v.input.period_end == quarter_end());
    assert!(missing(&listing).is_empty());
    // A recent market value needs no other evidence.
    let cap = company.price.close * count;
    company.set(Metric::MarketCap, PeriodType::Evidence, "2026-12-24", cap);
    assert!(missing(&company).is_empty());
}
