use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::domain::ProposedTransaction;
use crate::import::core::outcome::InstrumentKey;

use super::*;

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, day).unwrap()
}

fn mapped(row: usize, asset: &str, day: u32, kind: TransactionKind) -> MappedRow {
    MappedRow {
        source_row_number: row,
        instrument: InstrumentKey {
            exchange: "NASDAQ".into(),
            symbol: asset.into(),
            name: format!("Synthetic {asset}"),
            currency: "USD".into(),
            isin: None,
        },
        proposed: ProposedTransaction {
            kind,
            trade_date: date(day),
            quantity: 5,
            price: None,
            dividend_per_share: None,
            currency: None,
            fx_rate_to_base: None,
            brokerage_base: None,
        },
        source_value: None,
        source_currency: None,
        note: None,
        fx_warning: false,
        dividend_inputs: None,
    }
}

fn ledger_row(id: i64, day: u32, kind: TransactionKind) -> LedgerTransaction {
    LedgerTransaction {
        id,
        trade_date: date(day),
        kind,
        quantity: 5,
        price: None,
        dividend_per_share: None,
        fx_rate_to_base: None,
        brokerage_base: Decimal::ZERO,
    }
}

#[test]
fn splits_of_other_days_and_securities_do_not_move() {
    let buy = RowOutcome::Mapped(mapped(2, "AAA", 2, TransactionKind::Buy));
    let other_asset = RowOutcome::Mapped(mapped(3, "BBB", 2, TransactionKind::Split));
    let other_day = RowOutcome::Mapped(mapped(4, "AAA", 1, TransactionKind::Split));
    let sell = RowOutcome::Mapped(mapped(5, "AAA", 2, TransactionKind::Sell));
    let split = RowOutcome::Mapped(mapped(6, "AAA", 2, TransactionKind::Split));
    let input = vec![
        buy.clone(),
        other_asset.clone(),
        other_day.clone(),
        sell.clone(),
        split.clone(),
    ];
    assert_eq!(
        splits_first(input),
        vec![split, buy, other_asset, other_day, sell]
    );
}

#[test]
fn two_same_day_splits_keep_their_order() {
    let sale = RowOutcome::Mapped(mapped(2, "AAA", 2, TransactionKind::Sell));
    let first = RowOutcome::Mapped(mapped(3, "AAA", 2, TransactionKind::Split));
    let second = RowOutcome::Mapped(mapped(4, "AAA", 2, TransactionKind::Split));
    let input = vec![sale.clone(), first.clone(), second.clone()];
    assert_eq!(splits_first(input), vec![first, second, sale]);
}

#[test]
fn a_split_without_same_day_rows_sits_at_its_first_source_row() {
    let buy = RowOutcome::Mapped(mapped(2, "AAA", 1, TransactionKind::Buy));
    let early_split = RowOutcome::Mapped(mapped(3, "AAA", 3, TransactionKind::Split));
    let skipped = RowOutcome::Skip {
        asset_key: None,
        kind_and_date: None,
        note: RowNote {
            row: Some(5),
            code: "synthetic_skip",
            message: "Skipped test row".into(),
        },
    };
    let late_split = RowOutcome::Mapped(mapped(6, "AAA", 2, TransactionKind::Split));
    let sell = RowOutcome::Mapped(mapped(7, "AAA", 1, TransactionKind::Sell));
    // Avanza emits netted outcomes at the end, ordered by date.
    let input = vec![
        buy.clone(),
        skipped.clone(),
        sell.clone(),
        late_split.clone(),
        early_split.clone(),
    ];
    assert_eq!(
        splits_first(input),
        vec![buy, early_split, skipped, late_split, sell]
    );
}

#[test]
fn a_stored_same_day_dividend_does_not_block_a_new_split() {
    let ledger = [
        ledger_row(2, 1, TransactionKind::Sell),
        ledger_row(1, 2, TransactionKind::Dividend),
        ledger_row(3, 2, TransactionKind::Buy),
        ledger_row(4, 2, TransactionKind::Split),
    ];
    let split = mapped(3, "AAA", 2, TransactionKind::Split);
    assert!(stored_trade_errors(&ledger, 2, &BTreeSet::new(), |_| Some(&split)).is_empty());
}

#[test]
fn a_stored_split_is_ignored_but_a_new_split_after_a_stored_buy_is_refused() {
    let ledger = [
        ledger_row(1, 2, TransactionKind::Buy),
        ledger_row(2, 2, TransactionKind::Split),
        ledger_row(3, 2, TransactionKind::Split),
    ];
    let split = mapped(4, "AAA", 2, TransactionKind::Split);
    let listed = BTreeSet::from([1]);
    assert!(stored_trade_errors(&ledger[..2], 2, &listed, |_| Some(&split)).is_empty());
    let errors = stored_trade_errors(&ledger, 2, &listed, |_| Some(&split));
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].row, Some(4));
    assert_eq!(errors[0].code, "split_after_same_day_row");
    assert!(errors[0].message.contains("existing buy of 5 shares"));
    assert!(errors[0].message.contains("This export lists the trade"));
}

#[test]
fn a_split_without_a_mapped_row_is_skipped() {
    let ledger = [
        ledger_row(1, 1, TransactionKind::Buy),
        ledger_row(3, 1, TransactionKind::Split),
        ledger_row(2, 2, TransactionKind::Buy),
        ledger_row(4, 2, TransactionKind::Split),
    ];
    let split = mapped(5, "AAA", 2, TransactionKind::Split);
    let errors = stored_trade_errors(&ledger, 2, &BTreeSet::new(), |id| {
        (id == 4).then_some(&split)
    });
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].row, Some(5));
    assert_eq!(errors[0].code, SPLIT_AFTER_SAME_DAY_ROW);
}
