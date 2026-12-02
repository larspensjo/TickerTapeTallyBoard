use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;

use super::{outcome::PreparedImport, plan::PlanContext};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IgnoreEntry {
    pub isin: String,
    pub name: String,
    pub ignored_on: NaiveDate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidIsin;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IgnoredSecurity {
    pub isin: String,
    pub name: String,
    pub ignored_on: NaiveDate,
    pub asset_keys: BTreeSet<String>,
    pub rows_after_ignored: usize,
    pub has_ledger_rows: bool,
    pub default_selected: bool,
    pub skipped_reason: Option<String>,
}

pub fn normalize_isin(_raw: &str) -> Result<String, InvalidIsin> {
    unimplemented!("import ignore list")
}

pub fn ignored_export_keys(
    _prepared_unfiltered: &PreparedImport,
    _entries: &[IgnoreEntry],
) -> BTreeMap<String, BTreeSet<String>> {
    unimplemented!("import ignore list")
}

pub fn default_exclusion_with_ignored(
    _prepared_unfiltered: &PreparedImport,
    _entries: &[IgnoreEntry],
) -> BTreeSet<String> {
    unimplemented!("import ignore list")
}

pub fn same_security(_asset_key: &str, _ctx: &PlanContext) -> Option<i64> {
    unimplemented!("import ignore list")
}

pub fn can_ignore(_asset_key: &str, _ctx: &PlanContext) -> bool {
    unimplemented!("import ignore list")
}

pub fn has_ledger_rows(_asset_key: &str, _ctx: &PlanContext) -> bool {
    unimplemented!("import ignore list")
}

pub fn ignored_view(
    _entries: &[IgnoreEntry],
    _prepared_unfiltered: &PreparedImport,
    _ctx: &PlanContext,
    _applied_exclude: &BTreeSet<String>,
) -> Vec<IgnoredSecurity> {
    unimplemented!("import ignore list")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::avanza::{mapper::to_prepared, parser::parse_report};
    use crate::import::core::{
        outcome::{RowNote, RowOutcome, SourceKindCounts},
        plan::{build_plan, exclude_assets},
    };
    use crate::import::validation::reject_on_errors;

    const HEADER: &str = "Datum;Konto;Typ av transaktion;Värdepapper/beskrivning;Antal;Kurs;Belopp;Transaktionsvaluta;Courtage;Valutakurs;Instrumentvaluta;ISIN;Resultat\n";
    const FUND: &str = "SE0000000002";
    const FUND_BUY: &str = "2026-01-10;ISK;Köp;Synthetic Index Fund;5;10;;EUR;;;EUR;SE0000000002;";
    const STOCK_BUY: &str =
        "2026-01-11;ISK;Köp;Synthetic Stock;5;10;-500;SEK;0;10;USD;US0000000001;";

    fn prepared(rows: &[&str]) -> PreparedImport {
        let csv = format!("{HEADER}{}\n", rows.join("\n"));
        let report = parse_report(csv.as_bytes()).expect("synthetic Avanza report");
        to_prepared(&report)
    }

    fn entry(isin: &str) -> IgnoreEntry {
        IgnoreEntry {
            isin: isin.to_owned(),
            name: "Synthetic ignore entry".to_owned(),
            ignored_on: NaiveDate::from_ymd_opt(2026, 1, 10).expect("ignored day"),
        }
    }

    #[test]
    #[ignore = "fixed by the import ignore list"]
    fn normalize_isin_trims_uppercases_and_checks_form() {
        assert_eq!(normalize_isin(" \tse0000000002\n"), Ok(FUND.to_owned()));
        assert_eq!(normalize_isin("SE000000002"), Err(InvalidIsin));
        assert_eq!(normalize_isin("SE00000000020"), Err(InvalidIsin));
        assert_eq!(normalize_isin("SE000000000-"), Err(InvalidIsin));
        assert_eq!(normalize_isin("ÅE000000002"), Err(InvalidIsin));
    }

    #[test]
    #[ignore = "fixed by the import ignore list"]
    fn ignored_export_keys_are_the_exact_file_keys() {
        let lower_case_buy = FUND_BUY.replace(FUND, "se0000000002");
        let prepared = prepared(&[FUND_BUY, &lower_case_buy, STOCK_BUY]);
        let keys = ignored_export_keys(&prepared, &[entry(FUND), entry("IE0000000003")]);

        assert_eq!(
            keys,
            BTreeMap::from([(
                FUND.to_owned(),
                BTreeSet::from([FUND.to_owned(), "se0000000002".to_owned()]),
            )])
        );
    }

    #[test]
    #[ignore = "fixed by the import ignore list"]
    fn rows_after_counts_every_row_type_strictly_after_the_day() {
        let prepared = prepared(&[
            FUND_BUY,
            "2026-01-11;ISK;Köp;Synthetic Index Fund;2;11;;EUR;;;EUR;SE0000000002;",
            "2026-01-12;ISK;Split värdepapper;Synthetic Index Fund;0;;;;;;EUR;SE0000000002;",
            "2026-01-13;ISK;Insättning;Synthetic Index Fund;0;;75;EUR;;;EUR;SE0000000002;",
        ]);
        let view = ignored_view(
            &[entry(FUND)],
            &prepared,
            &PlanContext::default(),
            &BTreeSet::from([FUND.to_owned()]),
        );

        assert_eq!(view.len(), 1);
        assert_eq!(view[0].rows_after_ignored, 3);
    }

    #[test]
    #[ignore = "fixed by the import ignore list"]
    fn excluded_assets_leave_the_source_counts() {
        let prepared = prepared(&[
            FUND_BUY,
            STOCK_BUY,
            "2026-01-12;ISK;Sälj;Synthetic Index Fund;-1;10;;EUR;;;EUR;SE0000000002;",
            "2026-01-13;ISK;Split värdepapper;Synthetic Stock;-5;;;;;;USD;US0000000001;",
            "2026-01-13;ISK;Split värdepapper;Synthetic Stock;10;;;;;;USD;US0000000001;",
            "2026-01-14;ISK;Split värdepapper;Synthetic Index Fund;2;;;;;;EUR;SE0000000002;",
            "2026-01-15;ISK;Utdelning;Synthetic Index Fund;6;1;6;EUR;0;11;EUR;SE0000000002;",
            "2026-01-16;ISK;Utdelning;Synthetic Cash Entry;0;;3;SEK;;;SEK;;",
        ]);
        let excluded = default_exclusion_with_ignored(&prepared, &[entry(FUND)]);
        let effective = exclude_assets(&prepared, &excluded);

        assert_eq!(
            effective.counts,
            SourceKindCounts {
                rows: 4,
                buys: 1,
                sells: 0,
                splits: 2,
                dividends: 1,
            }
        );
    }

    #[test]
    #[ignore = "fixed by the import ignore list"]
    fn asset_less_error_still_blocks_after_partition() {
        let mut prepared = prepared(&[FUND_BUY, STOCK_BUY]);
        let global_error = RowNote {
            row: Some(4),
            code: "synthetic_global_error",
            message: "Invalid export row without a security".to_owned(),
        };
        prepared.outcomes.extend([
            RowOutcome::Error {
                asset_key: None,
                note: global_error.clone(),
            },
            RowOutcome::Error {
                asset_key: Some(FUND.to_owned()),
                note: RowNote {
                    row: Some(5),
                    code: "synthetic_fund_error",
                    message: "Invalid export row for the fund".to_owned(),
                },
            },
        ]);
        let excluded = default_exclusion_with_ignored(&prepared, &[entry(FUND)]);
        let effective = exclude_assets(&prepared, &excluded);
        let plan = build_plan(&effective, &PlanContext::default());

        assert_eq!(plan.errors, vec![global_error]);
        assert_eq!(
            reject_on_errors(&plan.errors)
                .expect_err("the asset-less error still blocks import")
                .code(),
            "synthetic_global_error"
        );
    }
}
