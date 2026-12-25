//! Answers recorded before the provider withdrew series must keep their results on
//! Holdings, the company card and in the Opportunities business check. The expected
//! file was written by the version before substitute figures existed.
use crate::{
    domain::{
        company_figures::*,
        fundamentals::{Classification, LinkStatus, Metric},
        opportunity_evidence::business_check::business_check,
        report_dates::{ReportCertainty, ReportDate},
        ProviderCode,
    },
    providers::yahoo_fundamentals::YahooFundamentalsClient,
};
use chrono::{DateTime, NaiveDate};
use rust_decimal_macros::dec;
use std::fmt::Write;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/fundamentals/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}
fn text(figure: &Figure) -> String {
    let codes: Vec<_> = figure.reasons.iter().map(|r| r.code).collect();
    format!(
        "{:?} {:?} {codes:?}",
        figure.certainty,
        figure.value.map(|v| v.round_dp(8).normalize())
    )
}
fn shown(quarter: &Quarter) -> Quarter {
    one_measure([quarter]).remove(0)
}

fn results() -> String {
    let today: NaiveDate = "2026-11-04".parse().unwrap();
    let source = SourceState {
        classification: Classification::Equity,
        status: LinkStatus::Usable,
        awaiting_figures: false,
        unreachable: false,
        last_success: None,
    };
    let rate = |date| FxRate {
        currency: "EUR".into(),
        date,
        sek_per_unit: dec!(10.9718),
    };
    let next = ReportDate {
        certainty: ReportCertainty::Unavailable,
        basis: None,
        date: None,
        days_until: None,
        period_end: None,
        observed_between: None,
        reasons: vec![],
    };
    let mut out = String::new();
    for symbol in [
        "msft",
        "asml_as",
        "evo_st",
        "volv_a_st",
        "volv_b_st",
        "tsm",
        "orly",
    ] {
        let values: Vec<_> = YahooFundamentalsClient::parse_response(&fixture(&format!(
            "yahoo_timeseries_{symbol}.json"
        )))
        .unwrap()
        .into_iter()
        .map(|input| ReportedValue {
            input,
            fetched_on: today,
        })
        .collect();
        let raw: serde_json::Value =
            serde_json::from_str(&fixture(&format!("yahoo_chart_{symbol}.json"))).unwrap();
        let chart = &raw["chart"]["result"][0];
        let closes = chart["indicators"]["quote"][0]["close"].as_array().unwrap();
        let prices: Vec<_> = chart["timestamp"]
            .as_array()
            .unwrap()
            .iter()
            .zip(closes)
            .filter(|(_, close)| !close.is_null())
            .map(|(time, close)| Price {
                date: DateTime::from_timestamp(time.as_i64().unwrap(), 0)
                    .unwrap()
                    .date_naive(),
                close: close.to_string().parse().unwrap(),
                currency: chart["meta"]["currency"].as_str().unwrap().into(),
                stale: false,
            })
            .collect();
        let on_or_before = |date| prices.iter().rev().find(|p| p.date <= date).cloned();
        let cap_date = values
            .iter()
            .filter(|v| v.input.metric == Metric::MarketCap)
            .map(|v| v.input.period_end)
            .max()
            .unwrap();
        // Any close will do for a comparison, so it is dated at the quarter end.
        let quarter_closes: Vec<_> = card_quarter_ends(&values)
            .into_iter()
            .map(|end| QuarterEndClose {
                period_end: end,
                close: on_or_before(end)
                    .or_else(|| prices.last().cloned())
                    .map(|price| LocatedClose {
                        price: Price { date: end, ..price },
                        provider: ProviderCode::new("yahoo"),
                        fetched_on: today,
                        split_adjusted_at_fetch: true,
                        fx: vec![rate(end)],
                    }),
            })
            .collect();
        let evidence_price = on_or_before(cap_date);
        let input = Inputs {
            today,
            values: &values,
            splits: &[],
            price: prices.last(),
            quarter_closes: &quarter_closes,
            evidence_price: evidence_price.as_ref(),
            fx: &[rate(cap_date)],
            source: &source,
            next_report: None,
        };
        for (page, f) in [
            ("holdings", compute_holdings(&input)),
            ("card", compute_card(&input)),
        ] {
            writeln!(out, "{symbol} {page} basis {:?}", f.share_basis.state).unwrap();
            for (name, figure) in [
                ("pe", &f.pe),
                ("ps", &f.ps),
                ("margin", &f.profit_margin),
                ("growth", &f.sales_growth),
            ] {
                writeln!(out, "{symbol} {page} {name} {}", text(figure)).unwrap();
            }
            let business = business_check(today, &f, &source, &next);
            let codes: Vec<_> = business.reasons.iter().map(|r| r.code).collect();
            writeln!(
                out,
                "{symbol} {page} business {:?} {codes:?} {:?} {:?} {:?}",
                business.state,
                business.profitable.passes,
                business.sales_not_shrinking.passes,
                business.earnings_not_sliding.passes
            )
            .unwrap();
            for q in f.quarters.iter().map(shown) {
                let (pe, ps) = match &q.valuation {
                    Some(v) => (text(&v.pe), text(&v.ps)),
                    None => Default::default(),
                };
                writeln!(
                    out,
                    "{symbol} {page} {} sales {} eps {} pe {pe} ps {ps}",
                    q.period_end,
                    text(&q.sales),
                    text(&q.eps)
                )
                .unwrap();
            }
        }
    }
    out
}

#[test]
fn answers_from_before_the_withdrawal_keep_every_result() {
    let (expected, actual) = (fixture("pre_withdrawal_results.txt"), results());
    for (expected, actual) in expected.lines().zip(actual.lines()) {
        assert_eq!(actual, expected);
    }
    assert_eq!(actual.lines().count(), expected.lines().count());
}
