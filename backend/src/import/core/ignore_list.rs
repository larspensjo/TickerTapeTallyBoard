use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;

use super::{
    outcome::{InstrumentKey, PreparedImport},
    plan::{build_plan, default_exclusion, PlanContext},
};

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

pub fn normalize_isin(raw: &str) -> Result<String, InvalidIsin> {
    let trimmed = raw.trim();
    if trimmed.len() != 12 || !trimmed.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err(InvalidIsin);
    }
    Ok(trimmed.to_ascii_uppercase())
}

pub fn ignored_export_keys(
    prepared_unfiltered: &PreparedImport,
    entries: &[IgnoreEntry],
) -> BTreeMap<String, BTreeSet<String>> {
    let stored_isins: BTreeSet<_> = entries.iter().map(|entry| entry.isin.as_str()).collect();
    let mut matched = BTreeMap::<_, BTreeSet<_>>::new();
    for asset_key in prepared_unfiltered.header.asset_source_tallies.keys() {
        let isin = asset_key.to_ascii_uppercase();
        if stored_isins.contains(isin.as_str()) {
            matched.entry(isin).or_default().insert(asset_key.clone());
        }
    }
    matched
}

pub fn default_exclusion_with_ignored(
    prepared_unfiltered: &PreparedImport,
    entries: &[IgnoreEntry],
) -> BTreeSet<String> {
    let mut excluded = default_exclusion(prepared_unfiltered);
    excluded.extend(
        ignored_export_keys(prepared_unfiltered, entries)
            .into_values()
            .flatten(),
    );
    excluded
}

pub fn same_security(asset_key: &str, ctx: &PlanContext) -> Option<i64> {
    let key = InstrumentKey {
        exchange: "AVANZA".to_owned(),
        symbol: asset_key.to_owned(),
        name: String::new(),
        currency: String::new(),
        isin: Some(asset_key.to_owned()),
    };
    // As in the write guard, any matching instrument with ledger rows takes
    // precedence over an empty one.
    ctx.existing_instruments
        .iter()
        .filter(|instrument| instrument.matches(&key))
        .min_by_key(|instrument| !ledger_has_rows(instrument.id, ctx))
        .map(|instrument| instrument.id)
}

pub fn can_ignore(asset_key: &str, ctx: &PlanContext) -> bool {
    !has_ledger_rows(asset_key, ctx)
}

pub fn has_ledger_rows(asset_key: &str, ctx: &PlanContext) -> bool {
    same_security(asset_key, ctx).is_some_and(|id| ledger_has_rows(id, ctx))
}

fn ledger_has_rows(instrument_id: i64, ctx: &PlanContext) -> bool {
    ctx.existing_ledgers
        .get(&instrument_id)
        .is_some_and(|ledger| !ledger.is_empty())
}

pub fn ignored_view(
    entries: &[IgnoreEntry],
    prepared_unfiltered: &PreparedImport,
    ctx: &PlanContext,
) -> Vec<IgnoredSecurity> {
    if entries.is_empty() {
        return Vec::new();
    }

    // The ignored list reports ordinary eligibility for un-ignore, even when
    // the current request explicitly selects one of its entries.
    let mut export_keys = ignored_export_keys(prepared_unfiltered, entries);
    let ordinary_assets: BTreeMap<_, _> = build_plan(prepared_unfiltered, &PlanContext::default())
        .assets
        .into_iter()
        .map(|asset| {
            (
                asset.asset_key,
                (asset.default_selected, asset.skipped_reason),
            )
        })
        .collect();
    let mut ignored = Vec::with_capacity(entries.len());
    for entry in entries {
        let asset_keys = export_keys.remove(&entry.isin).unwrap_or_default();
        let rows_after_ignored = asset_keys
            .iter()
            .flat_map(|key| &prepared_unfiltered.header.asset_source_tallies[key].dates)
            .filter(|date| **date > entry.ignored_on)
            .count();
        let mut eligibility = asset_keys.iter().filter_map(|key| ordinary_assets.get(key));
        let default_selected = eligibility.clone().any(|(selected, _)| *selected);
        let skipped_reason = if default_selected {
            None
        } else {
            eligibility.find_map(|(_, reason)| reason.clone())
        };
        ignored.push(IgnoredSecurity {
            isin: entry.isin.clone(),
            name: entry.name.clone(),
            ignored_on: entry.ignored_on,
            asset_keys,
            rows_after_ignored,
            has_ledger_rows: has_ledger_rows(&entry.isin, ctx),
            default_selected,
            skipped_reason,
        });
    }
    ignored.sort_by(|left, right| left.name.cmp(&right.name));
    ignored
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
    fn normalize_isin_trims_uppercases_and_checks_form() {
        assert_eq!(normalize_isin(" \tse0000000002\n"), Ok(FUND.to_owned()));
        assert_eq!(normalize_isin("SE000000002"), Err(InvalidIsin));
        assert_eq!(normalize_isin("SE00000000020"), Err(InvalidIsin));
        assert_eq!(normalize_isin("SE000000000-"), Err(InvalidIsin));
        assert_eq!(normalize_isin("ÅE000000002"), Err(InvalidIsin));
    }

    #[test]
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
    fn rows_after_counts_every_row_type_strictly_after_the_day() {
        let prepared = prepared(&[
            FUND_BUY,
            "2026-01-11;ISK;Köp;Synthetic Index Fund;2;11;;EUR;;;EUR;SE0000000002;",
            "2026-01-12;ISK;Split värdepapper;Synthetic Index Fund;0;;;;;;EUR;SE0000000002;",
            "2026-01-13;ISK;Insättning;Synthetic Index Fund;0;;75;EUR;;;EUR;SE0000000002;",
        ]);
        let view = ignored_view(&[entry(FUND)], &prepared, &PlanContext::default());

        assert_eq!(view.len(), 1);
        assert_eq!(view[0].rows_after_ignored, 3);
    }

    #[test]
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
