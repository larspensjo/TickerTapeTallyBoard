use std::collections::BTreeSet;

use rust_decimal_macros::dec;

use crate::domain::{derive_position, ConvictionLevel, ProposedTransaction};
use crate::import::core::conviction_guard::closing_convicted_positions;
use crate::import::core::covered_period::ExportAccounts;
use crate::import::core::outcome::{InstrumentKey, PlanHeader, RowNote, SourceKindCounts};
use crate::import::core::refresh_plan::build_refresh_plan;

use super::*;
use TransactionKind::{Buy, Dividend, Sell, Split};

const A: &str = "US0000000001";
const B: &str = "US0000000002";
const C: &str = "US0000000003";

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 4, day).unwrap()
}

fn instrument_key(id: i64) -> InstrumentKey {
    let isin = match id {
        1 => A,
        2 => B,
        3 => C,
        _ => panic!("unknown fixture instrument"),
    };
    InstrumentKey {
        exchange: "AVANZA".into(),
        symbol: isin.into(),
        name: format!("Example Security {id}"),
        currency: "USD".into(),
        isin: Some(isin.into()),
    }
}

fn context() -> PlanContext {
    PlanContext {
        existing_instruments: (1..=3)
            .map(|id| {
                let key = instrument_key(id);
                ExistingInstrument {
                    id,
                    exchange: key.exchange,
                    symbol: key.symbol,
                    currency: key.currency,
                    isin: key.isin,
                }
            })
            .collect(),
        ..PlanContext::default()
    }
}

fn mapped(id: i64, row: usize, kind: TransactionKind, day: u32, quantity: i64) -> MappedRow {
    let trade = matches!(kind, Buy | Sell);
    MappedRow {
        source_row_number: row,
        instrument: instrument_key(id),
        proposed: ProposedTransaction {
            kind,
            trade_date: date(day),
            quantity,
            price: trade.then_some(dec!(12)),
            dividend_per_share: (kind == Dividend).then_some(dec!(0.75)),
            currency: (kind != Split).then(|| "USD".into()),
            fx_rate_to_base: (kind != Split).then_some(dec!(10)),
            brokerage_base: None,
        },
        source_value: (kind != Split).then_some(dec!(37)),
        source_currency: (kind != Split).then(|| "USD".into()),
        note: None,
        fx_warning: false,
        dividend_inputs: None,
    }
}

fn batch(id: i64, instrument: i64, kind: TransactionKind, day: u32, quantity: i64) -> BatchRow {
    let row = mapped(instrument, 2, kind, day, quantity);
    BatchRow(StoredRow {
        instrument_id: instrument,
        ledger: LedgerTransaction {
            id,
            trade_date: row.proposed.trade_date,
            kind,
            quantity: stored_quantity(&row.proposed),
            price: row.proposed.price,
            dividend_per_share: row.proposed.dividend_per_share,
            fx_rate_to_base: row.proposed.fx_rate_to_base,
            brokerage_base: Decimal::ZERO,
        },
        currency: row.proposed.currency,
        brokerage: None,
        brokerage_currency: None,
        source_value: row.source_value,
        source_currency: row.source_currency,
        note: None,
        import_batch_id: Some(31),
    })
}

fn other(id: i64, instrument: i64, kind: TransactionKind, day: u32, quantity: i64) -> OtherRow {
    let mut row = batch(id, instrument, kind, day, quantity).0;
    row.import_batch_id = None;
    OtherRow(row)
}

fn skipped(kind: TransactionKind, day: u32) -> RowOutcome {
    RowOutcome::Skip {
        asset_key: Some(A.into()),
        kind_and_date: Some((kind, date(day))),
        note: RowNote {
            row: Some(90),
            code: "unreadable",
            message: "Synthetic skipped row".into(),
        },
    }
}

fn prepared(rows: Vec<MappedRow>) -> PreparedImport {
    PreparedImport {
        header: PlanHeader {
            title: "Synthetic export".into(),
            date_from: date(5),
            date_to: date(24),
            covered_period: Some(CoveredPeriod {
                first: date(5),
                last: date(24),
            }),
            accounts: ExportAccounts {
                names: BTreeSet::from(["Example Account".into()]),
                blank_seen: false,
                column_present: true,
            },
            asset_source_tallies: BTreeMap::new(),
        },
        counts: SourceKindCounts::default(),
        outcomes: rows.into_iter().map(RowOutcome::Mapped).collect(),
    }
}

fn inputs(batch_rows: Vec<BatchRow>, other_rows: Vec<OtherRow>) -> RefreshInputs {
    RefreshInputs {
        batch_id: 31,
        batch_rows,
        other_rows,
        max_existing_id: 100,
    }
}

fn diff(prepared: &PreparedImport, inputs: &RefreshInputs, excluded: &[&str]) -> RefreshDiff {
    let scope = ExportScope::from_prepared(prepared);
    let excluded = excluded.iter().map(|key| (*key).to_string()).collect();
    build_refresh_diff(prepared, &context(), inputs, &scope, &excluded).unwrap()
}

fn pair_target(removal: &RefreshRemoval) -> Option<NaiveDate> {
    match removal.reason {
        RemovalReason::Redated { new_date, .. } => Some(new_date),
        RemovalReason::NotInExport => None,
    }
}

#[test]
fn identity_ignores_note_fx_brokerage_and_source_value() {
    let mut old = batch(1, 1, Buy, 10, 8);
    old.0.note = Some("Edited note".into());
    old.0.ledger.fx_rate_to_base = Some(dec!(11));
    old.0.ledger.brokerage_base = dec!(9);
    old.0.brokerage = Some(dec!(9));
    old.0.source_value = Some(dec!(999));
    let prepared = prepared(vec![mapped(1, 2, Buy, 10, 8)]);
    let diff = diff(&prepared, &inputs(vec![old.clone()], vec![]), &[]);

    assert!(diff.removals.is_empty());
    assert!(diff.inserts.is_empty());
    assert!(diff.fills.is_empty());
    assert_eq!(diff.kept[0].reason, KeepReason::Matched);
    assert_eq!(diff.kept[0].row, old);
}

#[test]
fn identity_distinguishes_date_quantity_and_price() {
    let old = batch(1, 1, Buy, 10, 8);
    let identity = RowIdentity::from_ledger(1, &old.0.ledger);
    let mut different_price = mapped(1, 2, Buy, 10, 8);
    different_price.proposed.price = Some(dec!(13));
    for row in [
        mapped(1, 2, Buy, 11, 8),
        mapped(1, 2, Buy, 10, 9),
        different_price,
    ] {
        assert_ne!(identity, RowIdentity::from_proposed(1, &row.proposed));
    }
}

#[test]
fn predicted_ledger_closes_on_redated_full_sale() {
    let prepared = prepared(vec![mapped(1, 2, Sell, 13, 8)]);
    let inputs = inputs(
        vec![batch(1, 1, Buy, 2, 8), batch(2, 1, Sell, 10, 8)],
        vec![],
    );
    let plan = build_refresh_plan(&prepared, &context(), &inputs, &BTreeSet::new());
    let diff = plan.changes.as_ref().unwrap();
    assert_eq!(pair_target(&diff.removals[0]), Some(date(13)));
    let ledger = &diff.predicted_ledgers[A];
    assert_eq!(derive_position(ledger).unwrap().quantity, 0);
    assert_eq!(
        ledger.iter().map(|row| row.id).collect::<Vec<_>>(),
        [1, 101]
    );
    assert!(plan.errors.is_empty());
    assert_eq!(plan.assets[0].counts.redated, 1);
    assert!(plan.assets[0].has_proposed_change);
    let warning = plan
        .warnings
        .iter()
        .find(|note| note.code == "redated_by_avanza")
        .unwrap();
    assert!(warning.message.contains("2026-04-10"));
    assert!(warning.message.contains("2026-04-13"));
}

#[test]
fn in_window_unmatched_batch_row_is_a_not_in_export_removal() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 24, 8)]);
    let inputs = inputs(vec![batch(1, 1, Buy, 5, 6)], vec![]);
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(diff.removals.len(), 1);
    assert_eq!(diff.removals[0].reason, RemovalReason::NotInExport);
    assert!(diff.requires_removal_tick());
    assert!(diff.change_token().is_some());
}

fn removal_warning_message(batch_rows: Vec<BatchRow>) -> String {
    let prepared = prepared(vec![mapped(1, 2, Buy, 24, 8)]);
    let inputs = inputs(batch_rows, vec![]);
    let plan = build_refresh_plan(&prepared, &context(), &inputs, &BTreeSet::new());
    plan.warnings
        .into_iter()
        .find(|note| note.code == "will_be_removed")
        .expect("removal warning")
        .message
}

#[test]
fn removal_warning_uses_singular_for_one_row() {
    assert_eq!(
        removal_warning_message(vec![batch(1, 1, Buy, 5, 6)]),
        "Remove 1 row Avanza no longer lists."
    );
}

#[test]
fn removal_warning_uses_plural_for_two_rows() {
    assert_eq!(
        removal_warning_message(vec![batch(1, 1, Buy, 5, 6), batch(2, 1, Buy, 6, 4)]),
        "Remove 2 rows Avanza no longer lists."
    );
}

#[test]
fn pre_window_unmatched_batch_row_is_kept() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 11, 8)]);
    let inputs = inputs(vec![batch(1, 1, Buy, 1, 6)], vec![]);
    let diff = diff(&prepared, &inputs, &[]);
    assert!(diff.removals.is_empty());
    assert_eq!(diff.kept[0].reason, KeepReason::OutOfPeriod);
    assert_eq!(diff.per_asset[A].kept_out_of_period, 1);
}

#[test]
fn redate_pairs_within_seven_days_same_price_and_amount() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 18, 8)]);
    let inputs = inputs(vec![batch(1, 1, Buy, 11, 8)], vec![]);
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(pair_target(&diff.removals[0]), Some(date(18)));
    assert_eq!(diff.inserts.len(), 1);
    assert!(!diff.requires_removal_tick());
}

#[test]
fn redate_pairs_unsettled_old_row_inside_the_period() {
    let mut old = batch(1, 1, Buy, 10, 8);
    old.0.ledger.fx_rate_to_base = None;
    old.0.source_value = Some(dec!(96));
    let mut new = mapped(1, 2, Buy, 10, 8);
    new.proposed.price = Some(dec!(13));
    let plan = build_refresh_plan(
        &prepared(vec![new]),
        &context(),
        &inputs(vec![old], vec![]),
        &BTreeSet::new(),
    );
    let diff = plan.changes.as_ref().unwrap();
    assert_eq!(pair_target(&diff.removals[0]), Some(date(10)));
    assert!(plan
        .warnings
        .iter()
        .any(|note| note.code == "updated_by_avanza"));
}

#[test]
fn edge_pairing_requires_equal_price_and_amount() {
    let mut old = batch(1, 1, Buy, 3, 8);
    old.0.ledger.fx_rate_to_base = None;
    old.0.ledger.price = Some(dec!(11));
    old.0.source_value = Some(dec!(88));
    let diff = diff(
        &prepared(vec![mapped(1, 2, Buy, 5, 8)]),
        &inputs(vec![old], vec![]),
        &[],
    );
    assert!(diff.removals.is_empty());
    assert_eq!(diff.kept[0].reason, KeepReason::OutOfPeriod);
    assert_eq!(diff.inserts.len(), 1);
}

#[test]
fn redate_does_not_pair_at_eight_days() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 19, 8)]);
    let inputs = inputs(vec![batch(1, 1, Buy, 11, 8)], vec![]);
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(diff.removals[0].reason, RemovalReason::NotInExport);
    assert!(diff.removals[0].labels.is_empty());
}

#[test]
fn redate_pairs_across_both_edges() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 5, 8), mapped(1, 3, Buy, 24, 8)]);
    let inputs = inputs(
        vec![batch(1, 1, Buy, 3, 8), batch(2, 1, Buy, 26, 8)],
        vec![],
    );
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(
        diff.removals.iter().map(pair_target).collect::<Vec<_>>(),
        [Some(date(5)), Some(date(24))]
    );
    assert!(!diff.requires_removal_tick());
}

#[test]
fn ambiguous_inside_pair_becomes_a_labelled_removal() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 12, 8), mapped(1, 3, Buy, 14, 8)]);
    let inputs = inputs(vec![batch(1, 1, Buy, 10, 8)], vec![]);
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(diff.removals[0].reason, RemovalReason::NotInExport);
    assert_eq!(diff.removals[0].labels, [RemovalLabel::PossiblyRedated]);
    assert_eq!(diff.inserts.len(), 2);
}

#[test]
fn ambiguous_edge_pair_keeps_the_outside_row() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 5, 8)]);
    let inputs = inputs(vec![batch(1, 1, Buy, 2, 8), batch(2, 1, Buy, 3, 8)], vec![]);
    let diff = diff(&prepared, &inputs, &[]);
    assert!(diff.removals.is_empty());
    assert_eq!(diff.kept_counts[&KeepReason::OutOfPeriod], 2);
    assert_eq!(diff.inserts.len(), 1);
}

#[test]
fn unreadable_marker_runs_before_pairing() {
    let mut prepared = prepared(vec![mapped(1, 2, Sell, 13, 8)]);
    prepared.outcomes.push(skipped(Sell, 10));
    let inputs = inputs(vec![batch(1, 1, Sell, 9, 8)], vec![]);
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(diff.kept[0].reason, KeepReason::Unreadable);
    assert!(diff.removals.is_empty());
    assert_eq!(diff.inserts.len(), 1);
}

#[test]
fn unreadable_row_protects_only_its_kind() {
    let mut prepared = prepared(vec![mapped(1, 2, Sell, 22, 8)]);
    prepared.outcomes.push(skipped(Dividend, 9));
    let inputs = inputs(
        vec![batch(1, 1, Dividend, 10, 8), batch(2, 1, Sell, 10, 8)],
        vec![],
    );
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(diff.kept[0].row.0.ledger.id, 1);
    assert_eq!(diff.kept[0].reason, KeepReason::Unreadable);
    assert_eq!(diff.removals[0].row.0.ledger.id, 2);
    assert_eq!(diff.removals[0].reason, RemovalReason::NotInExport);
}

#[test]
fn splits_and_dividends_never_auto_pair() {
    let mut dividend = mapped(1, 3, Dividend, 13, 6);
    dividend.proposed.dividend_per_share = Some(dec!(1));
    let prepared = prepared(vec![
        mapped(1, 2, Buy, 5, 8),
        dividend,
        mapped(1, 4, Split, 13, 8),
    ]);
    let inputs = inputs(
        vec![batch(1, 1, Dividend, 10, 8), batch(2, 1, Split, 10, 8)],
        vec![],
    );
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(diff.removals.len(), 2);
    assert!(diff
        .removals
        .iter()
        .all(|removal| removal.reason == RemovalReason::NotInExport));
    assert_eq!(
        diff.removals[0].labels,
        [RemovalLabel::DividendRestatedByAvanza]
    );
    assert_eq!(diff.inserts.len(), 3);
    assert!(diff.requires_removal_tick());
}

#[test]
fn twin_hint_on_unmatched_row_beside_a_matched_copy() {
    let prepared = prepared(vec![mapped(1, 2, Sell, 13, 8)]);
    let inputs = inputs(
        vec![batch(1, 1, Sell, 10, 8), batch(2, 1, Sell, 13, 8)],
        vec![],
    );
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(diff.kept[0].row.0.ledger.id, 2);
    assert!(diff.inserts.is_empty());
    assert_eq!(diff.removals[0].reason, RemovalReason::NotInExport);
    assert_eq!(
        diff.removals[0].labels,
        [RemovalLabel::LikelyEarlierRedateTwin]
    );
    assert!(diff.requires_removal_tick());
}

#[test]
fn twin_still_counts_toward_redate_ambiguity() {
    let mut prepared = prepared(vec![mapped(1, 2, Sell, 13, 8), mapped(1, 3, Sell, 11, 8)]);
    prepared.header.covered_period = Some(CoveredPeriod {
        first: date(11),
        last: date(13),
    });
    let earlier_twin = batch(1, 1, Sell, 10, 8);
    let mut unsettled = batch(2, 1, Sell, 12, 8);
    unsettled.0.ledger.fx_rate_to_base = None;
    unsettled.0.source_value = Some(dec!(38));
    let matched = batch(3, 1, Sell, 13, 8);
    let inputs = inputs(vec![earlier_twin, unsettled, matched], vec![]);

    let diff = diff(&prepared, &inputs, &[]);

    assert_eq!(diff.removals.len(), 1);
    let removal = &diff.removals[0];
    assert_eq!(removal.row.0.ledger.id, 2);
    assert_eq!(removal.reason, RemovalReason::NotInExport);
    assert_eq!(removal.labels, [RemovalLabel::PossiblyRedated]);
    assert!(diff.requires_removal_tick());
}

#[test]
fn batch_rows_match_before_other_rows() {
    let mut prepared = prepared(vec![mapped(1, 2, Buy, 10, 8)]);
    let inputs = inputs(vec![batch(1, 1, Buy, 10, 8)], vec![other(2, 1, Buy, 10, 8)]);
    let first = diff(&prepared, &inputs, &[]);
    assert!(first.inserts.is_empty());
    assert!(first.removals.is_empty());
    assert!(first.matched_to_other.is_empty());
    assert_eq!(first.kept[0].reason, KeepReason::Matched);

    prepared
        .outcomes
        .push(RowOutcome::Mapped(mapped(1, 3, Buy, 10, 8)));
    let second = diff(&prepared, &inputs, &[]);
    assert!(second.inserts.is_empty());
    assert_eq!(second.matched_to_other[0].row.0.ledger.id, 2);
}

#[test]
fn other_rows_are_never_removed() {
    let mut manual = other(2, 1, Buy, 10, 7);
    manual.0.ledger.fx_rate_to_base = None;
    let prepared = prepared(vec![mapped(1, 2, Buy, 10, 7), mapped(1, 3, Buy, 20, 9)]);
    let inputs = inputs(
        vec![batch(1, 1, Buy, 10, 6)],
        vec![manual, other(3, 1, Buy, 12, 8)],
    );
    let diff = diff(&prepared, &inputs, &[]);
    assert_eq!(
        diff.removals
            .iter()
            .map(|row| row.row.0.ledger.id)
            .collect::<Vec<_>>(),
        [1]
    );
    assert!(diff.fills.is_empty());
    assert_eq!(diff.matched_to_other[0].row.0.ledger.id, 2);
    assert_eq!(
        diff.predicted_ledgers[A]
            .iter()
            .map(|row| row.id)
            .collect::<Vec<_>>(),
        [2, 3, 102]
    );
}

#[test]
fn deselected_and_unmentioned_instruments_are_untouched() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 10, 7), mapped(2, 3, Buy, 10, 9)]);
    let inputs = inputs(
        vec![batch(2, 2, Buy, 10, 8), batch(3, 3, Buy, 10, 8)],
        vec![],
    );
    let excluded = BTreeSet::from([B.to_string()]);
    let plan = build_refresh_plan(&prepared, &context(), &inputs, &excluded);
    let diff = plan.changes.as_ref().unwrap();
    assert_eq!(plan.excluded(), &excluded);
    assert!(diff.removals.is_empty());
    assert_eq!(diff.inserts.len(), 1);
    assert_eq!(diff.inserts[0].asset_key, A);
    assert_eq!(diff.kept_counts[&KeepReason::Deselected], 1);
    assert_eq!(diff.kept_counts[&KeepReason::Unmentioned], 1);
    assert!(plan
        .assets
        .iter()
        .any(|group| group.asset.asset_key == B && !group.has_proposed_change));
}

#[test]
fn absent_kind_is_never_removed() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 8, 8)]);
    let inputs = inputs(vec![batch(1, 1, Dividend, 12, 8)], vec![]);
    let diff = diff(&prepared, &inputs, &[]);
    assert!(diff.removals.is_empty());
    assert_eq!(diff.kept[0].reason, KeepReason::AbsentKind);
}

#[test]
fn absent_kind_is_counted_for_the_notice() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 8, 8), mapped(2, 3, Buy, 8, 8)]);
    let inputs = inputs(
        vec![
            batch(1, 1, Dividend, 12, 8),
            batch(2, 1, Dividend, 24, 8),
            batch(3, 1, Dividend, 25, 8),
            batch(4, 2, Dividend, 12, 8),
            batch(5, 3, Dividend, 12, 8),
        ],
        vec![],
    );
    let diff = diff(&prepared, &inputs, &[B]);
    assert_eq!(
        diff.kept_absent_kinds,
        [AbsentKindCount {
            kind: Dividend,
            count: 2
        }]
    );
    assert!(diff.removals.is_empty());
    assert!(!diff.requires_removal_tick());
    assert_eq!(diff.change_token(), None);
}

#[test]
fn settlement_fill_keeps_id_and_note_and_never_overwrites() {
    let mut edited = batch(1, 1, Buy, 10, 8);
    edited.0.note = Some("Keep this note".into());
    edited.0.ledger.fx_rate_to_base = None;
    edited.0.ledger.brokerage_base = dec!(9);
    edited.0.brokerage = Some(dec!(9));
    edited.0.brokerage_currency = Some("SEK".into());
    let mut missing = batch(2, 1, Buy, 11, 8);
    missing.0.ledger.fx_rate_to_base = None;
    missing.0.source_value = None;
    missing.0.source_currency = None;
    let mut settled = batch(3, 1, Buy, 12, 8);
    settled.0.ledger.fx_rate_to_base = Some(dec!(13));
    let prepared = prepared(
        (10..=12)
            .enumerate()
            .map(|(index, day)| {
                let mut row = mapped(1, index + 2, Buy, day, 8);
                row.proposed.brokerage_base = Some(dec!(2));
                row.source_value = Some(dec!(970));
                row.source_currency = Some("SEK".into());
                row
            })
            .collect(),
    );
    let plan = build_refresh_plan(
        &prepared,
        &context(),
        &inputs(vec![edited, missing, settled], vec![]),
        &BTreeSet::new(),
    );
    let diff = plan.changes.as_ref().unwrap();
    assert!(diff.removals.is_empty());
    assert!(diff.inserts.is_empty());
    assert_eq!(diff.fills.len(), 2);
    assert_eq!(diff.fills[0].row.0.ledger.id, 1);
    assert_eq!(diff.fills[0].row.0.note.as_deref(), Some("Keep this note"));
    assert_eq!(diff.fills[0].source_value, None);
    assert_eq!(diff.fills[0].source_currency, None);
    assert_eq!(diff.fills[0].brokerage, None);
    assert_eq!(diff.fills[1].source_value, Some(dec!(970)));
    assert_eq!(diff.fills[1].source_currency.as_deref(), Some("SEK"));
    assert_eq!(diff.fills[1].brokerage, Some(dec!(2)));
    assert_eq!(diff.fills[1].brokerage_currency.as_deref(), Some("SEK"));
    let ledger = &diff.predicted_ledgers[A];
    assert_eq!(ledger[0].id, 1);
    assert_eq!(ledger[0].fx_rate_to_base, Some(dec!(10)));
    assert_eq!(ledger[0].brokerage_base, dec!(9));
    assert_eq!(ledger[2].fx_rate_to_base, Some(dec!(13)));
    assert!(plan.assets[0].has_proposed_change);
    assert_eq!(plan.already_imported_assets.len(), 0);
}

#[test]
fn token_changes_when_a_removed_row_is_edited_in_place() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 22, 8)]);
    let mut inputs = inputs(vec![batch(1, 1, Buy, 10, 8)], vec![]);
    let before = diff(&prepared, &inputs, &[]).change_token().unwrap();
    inputs.batch_rows[0].0.note = Some("Edited in place".into());
    let after = diff(&prepared, &inputs, &[]).change_token().unwrap();
    assert_ne!(before, after);
}

#[test]
fn restatement_details_do_not_change_the_token() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 5, 8), mapped(1, 3, Dividend, 13, 6)]);
    let inputs = inputs(vec![batch(1, 1, Dividend, 10, 8)], vec![]);
    let mut diff = diff(&prepared, &inputs, &[]);
    assert_eq!(
        diff.removals[0].restated_by,
        [DividendRestatement {
            source_row_number: 3,
            share_count: 6,
            count_from_file: false,
        }]
    );
    let token_with_details = diff.change_token().unwrap();
    diff.removals[0].restated_by.clear();
    assert_eq!(diff.change_token().unwrap(), token_with_details);
}

#[test]
fn token_covers_redate_pairs_and_fills() {
    let mut unsettled = batch(3, 1, Buy, 13, 6);
    unsettled.0.ledger.fx_rate_to_base = None;
    let inputs = inputs(
        vec![batch(1, 1, Buy, 10, 5), batch(2, 1, Buy, 12, 8), unsettled],
        vec![],
    );
    let mut different = mapped(1, 2, Buy, 16, 8);
    different.source_value = Some(dec!(41));
    let mut identical = mapped(1, 3, Buy, 13, 6);
    identical.proposed.fx_rate_to_base = None;
    let baseline = diff(&prepared(vec![different, identical.clone()]), &inputs, &[]).change_token();

    let mut redated = mapped(1, 2, Buy, 16, 8);
    let redated_token = diff(
        &prepared(vec![redated.clone(), identical.clone()]),
        &inputs,
        &[],
    )
    .change_token();
    assert_ne!(baseline, redated_token);
    redated.note = Some("Paired insert edit".into());
    let changed_pair = diff(
        &prepared(vec![redated.clone(), identical.clone()]),
        &inputs,
        &[],
    )
    .change_token();
    assert_ne!(redated_token, changed_pair);

    identical.proposed.fx_rate_to_base = Some(dec!(11));
    let filled = diff(
        &prepared(vec![redated.clone(), identical.clone()]),
        &inputs,
        &[],
    )
    .change_token();
    assert_ne!(changed_pair, filled);
    identical.proposed.fx_rate_to_base = Some(dec!(12));
    assert_ne!(
        filled,
        diff(&prepared(vec![redated, identical]), &inputs, &[]).change_token()
    );
}

#[test]
fn token_includes_the_deselected_set() {
    let prepared = prepared(vec![mapped(1, 2, Buy, 22, 8), mapped(2, 3, Buy, 12, 8)]);
    let inputs = inputs(
        vec![batch(1, 1, Buy, 10, 8), batch(2, 2, Buy, 12, 8)],
        vec![],
    );
    let before = diff(&prepared, &inputs, &[]);
    let after = diff(&prepared, &inputs, &[B]);
    assert_eq!(before.removals, after.removals);
    assert_eq!(before.inserts, after.inserts);
    assert_eq!(before.fills, after.fills);
    assert_ne!(
        before.change_token().unwrap(),
        after.change_token().unwrap()
    );
}

#[test]
fn guard_does_not_flag_a_redated_partial_sale() {
    let old = vec![batch(1, 1, Buy, 2, 10), batch(2, 1, Sell, 10, 6)];
    let ledger: Vec<_> = old.iter().map(|row| row.0.ledger.clone()).collect();
    let ctx = context();
    let plan = build_refresh_plan(
        &prepared(vec![mapped(1, 2, Sell, 13, 6)]),
        &ctx,
        &inputs(old, vec![]),
        &BTreeSet::new(),
    );
    let guard = plan
        .guard_instrument(
            A,
            &ctx.existing_instruments[0],
            ConvictionLevel::High,
            &ledger,
        )
        .unwrap();
    assert_eq!(guard.current_quantity, 4);
    assert_eq!(guard.predicted_quantity, 4);
    assert!(closing_convicted_positions(&[guard]).is_empty());
}
