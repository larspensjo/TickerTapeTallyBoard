use crate::import::avanza::{mapper::to_prepared, parser::parse_report};
use crate::import::core::plan::PlanContext;
use crate::import::core::refresh_diff::RefreshInputs;
use crate::import::core::refresh_plan::build_refresh_plan;

use super::*;
use TransactionKind::{Buy, Dividend, Sell};

const HEADER: &str =
    "Datum;Typ av transaktion;Värdepapper/beskrivning;Antal;Kurs;Belopp;Transaktionsvaluta;Courtage;Valutakurs;Instrumentvaluta;ISIN";
const BUY: &str = "2026-04-08;Köp;Example Security;5;12;-60;USD;;;USD;US0000000001";
const DIVIDEND: &str = "2026-04-08;Utdelning;Example Security;5;1;5;USD;;;USD;US0000000001";

fn prepared(csv: &str) -> PreparedImport {
    to_prepared(&parse_report(csv.as_bytes()).unwrap())
}

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 4, day).unwrap()
}

#[test]
fn period_spans_every_row_including_skipped_and_deselected() {
    let rows = [
        format!("{BUY};Account A"),
        "2026-04-02;Utdelning;Example Security;5;;;USD;;;USD;US0000000001;Account A".into(),
        "2026-04-28;Sälj;Example Security B;1;17;17;USD;;;USD;US0000000002;Account A".into(),
        "2026-04-29;Köp;Example Fund;0,5;12;-6;USD;;;USD;US0000000003;Account A".into(),
        "2026-04-14;Skatt;Example Tax;0;;-3;USD;;;USD;US0000000004;Account A".into(),
    ];
    let prepared = prepared(&format!("{HEADER};Konto\n{}\n", rows.join("\n")));
    let exclude = BTreeSet::from(["US0000000002".into(), "US0000000003".into()]);
    let plan = build_refresh_plan(
        &prepared,
        &PlanContext::default(),
        &RefreshInputs::default(),
        &exclude,
    );

    let scope = plan.scope;
    let period = scope.period.unwrap();
    assert_eq!((period.first, period.last), (date(2), date(29)));
    assert!(period.contains(date(2)) && period.contains(date(29)));
    assert!(scope.has_kind(Buy) && scope.has_kind(Sell) && scope.has_kind(Dividend));
    assert_eq!(scope.unreadable[0].kind, Dividend);
    assert_eq!(scope.unreadable[0].trade_date, date(2));
    assert_eq!(scope.unreadable[1].kind, Buy);
    assert_eq!(scope.unreadable[1].trade_date, date(29));
    assert!(scope.mentioned.contains("US0000000002"));
    assert!(scope.mentioned.contains("US0000000003"));
    assert!(!scope.mentioned.contains("US0000000004"));
    assert!(plan.changes.is_ok());
}

#[test]
fn no_dated_rows_has_no_period_and_refuses() {
    let prepared = prepared(&format!("{HEADER};Konto\n"));
    assert_eq!(prepared.header.covered_period, None);
    let scope = ExportScope::from_prepared(&prepared);
    assert_eq!(
        refresh_refusal(&scope).map(RefreshRefusal::code),
        Some("refresh_no_dated_rows")
    );
}

#[test]
fn export_without_buys_or_sells_refuses() {
    let prepared = prepared(&format!("{HEADER};Konto\n{DIVIDEND};Account A\n"));
    let scope = ExportScope::from_prepared(&prepared);
    assert_eq!(
        refresh_refusal(&scope).map(RefreshRefusal::code),
        Some("refresh_no_trades")
    );
}

#[test]
fn missing_blank_or_multiple_accounts_refuse() {
    for csv in [
        format!("{HEADER}\n{BUY}\n"),
        format!("{HEADER};Konto\n{BUY};Account A\n{BUY};\n"),
        format!("{HEADER};Konto\n{BUY};Account A\n{BUY};Account B\n"),
    ] {
        let scope = ExportScope::from_prepared(&prepared(&csv));
        assert_eq!(
            refresh_refusal(&scope).map(RefreshRefusal::code),
            Some("refresh_account_unclear")
        );
    }
}
