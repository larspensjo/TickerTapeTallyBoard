use std::collections::BTreeMap;

use crate::domain::{
    currency::{same_currency, subunit_of},
    TransactionKind,
};

use super::outcome::{MappedRow, RowNote};
use super::plan::PlanContext;

pub(super) fn is_trade(row: &MappedRow) -> bool {
    matches!(
        row.proposed.kind,
        TransactionKind::Buy | TransactionKind::Sell
    )
}

pub(super) fn row_currency(row: &MappedRow) -> &str {
    if row.proposed.kind == TransactionKind::Split {
        &row.instrument.currency
    } else {
        row.proposed.currency.as_deref().unwrap_or_default()
    }
}

fn file_currency_priority(row: &MappedRow) -> (u8, usize) {
    let priority = if row_currency(row).trim().is_empty() {
        2
    } else if is_trade(row) {
        0
    } else {
        1
    };
    (priority, row.source_row_number)
}

pub(super) fn file_currency_rows<'a>(rows: &[&'a MappedRow]) -> BTreeMap<String, &'a MappedRow> {
    let mut by_asset = BTreeMap::new();
    for &row in rows {
        let first = by_asset.entry(row.instrument.asset_key()).or_insert(row);
        if file_currency_priority(row) < file_currency_priority(first) {
            *first = row;
        }
    }
    by_asset
}

pub(super) fn trading_currencies<'a>(
    rows: &[&'a MappedRow],
    ctx: &'a PlanContext,
) -> BTreeMap<String, &'a str> {
    file_currency_rows(rows)
        .into_iter()
        .map(|(key, row)| {
            let currency = ctx
                .existing_instruments
                .iter()
                .find(|instrument| instrument.matches(&row.instrument))
                .map_or_else(
                    || row_currency(row),
                    |instrument| instrument.currency.as_str(),
                );
            (key, currency)
        })
        .collect()
}

pub(super) fn currency_error(row: &MappedRow, trading_currency: &str) -> Option<RowNote> {
    let currency = row_currency(row);
    if currency.trim().is_empty() {
        return None;
    }

    let matches_trading_currency = same_currency(currency, trading_currency);
    let message = match row.proposed.kind {
        TransactionKind::Buy | TransactionKind::Sell if !matches_trading_currency => {
            format!("row currency {currency:?} differs from trading currency {trading_currency:?}")
        }
        TransactionKind::Dividend
            if same_currency(trading_currency, "SEK") && !matches_trading_currency =>
        {
            format!(
                "Dividend currency {currency:?} differs from SEK security currency. A SEK security's dividends must be in SEK."
            )
        }
        TransactionKind::Dividend if subunit_of(currency).is_some() => {
            format!("Dividend currency {currency:?} is a sub-unit currency. Dividends require a main currency.")
        }
        _ => return None,
    };
    Some(RowNote {
        row: Some(row.source_row_number),
        code: "currency_mismatch",
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::ProposedTransaction;
    use crate::import::avanza::{mapper::to_prepared, parser::parse_report};
    use crate::import::core::{
        outcome::InstrumentKey,
        plan::{build_plan, ExistingInstrument},
    };
    use chrono::NaiveDate;
    use rust_decimal_macros::dec;

    fn mapped_row(source_row_number: usize, kind: TransactionKind, currency: &str) -> MappedRow {
        let is_dividend = kind == TransactionKind::Dividend;
        MappedRow {
            source_row_number,
            instrument: InstrumentKey {
                exchange: "AVANZA".into(),
                symbol: "US0000000001".into(),
                name: "Synthetic Stock".into(),
                currency: currency.into(),
                isin: Some("US0000000001".into()),
            },
            proposed: ProposedTransaction {
                kind,
                trade_date: NaiveDate::from_ymd_opt(2026, 1, 5).unwrap(),
                quantity: 5,
                price: (!is_dividend).then_some(dec!(10)),
                dividend_per_share: is_dividend.then_some(dec!(0.5)),
                currency: Some(currency.into()),
                fx_rate_to_base: Some(dec!(10)),
                brokerage_base: None,
            },
            source_value: None,
            source_currency: None,
            note: None,
            fx_warning: false,
            dividend_inputs: None,
        }
    }

    #[test]
    fn a_dividend_listed_first_does_not_name_a_new_security() {
        let dividend = mapped_row(2, TransactionKind::Dividend, "USD");
        let first_buy = mapped_row(3, TransactionKind::Buy, "EUR");
        let second_buy = mapped_row(4, TransactionKind::Buy, "EUR");
        let rows = [&dividend, &first_buy, &second_buy];
        let context = PlanContext::default();

        assert_eq!(file_currency_rows(&rows)["US0000000001"], &first_buy);
        assert_eq!(trading_currencies(&rows, &context)["US0000000001"], "EUR");
    }

    #[test]
    fn a_first_trade_with_no_currency_does_not_set_the_trading_currency() {
        let csv = concat!(
            "Datum;Konto;Typ av transaktion;Värdepapper/beskrivning;Antal;Kurs;Belopp;Transaktionsvaluta;Courtage;Valutakurs;Instrumentvaluta;ISIN;Resultat\n",
            "2026-01-05;ISK;Köp;Synthetic Stock;5;10;-500;SEK;0;10;;US0000000001;\n",
            "2026-01-06;ISK;Köp;Synthetic Stock;5;10;-500;SEK;0;10;EUR;US0000000001;\n",
            "2026-01-07;ISK;Köp;Synthetic Stock;5;10;-500;SEK;0;10;USD;US0000000001;\n",
        );
        let prepared = to_prepared(&parse_report(csv.as_bytes()).expect("synthetic report"));
        let plan = build_plan(&prepared, &PlanContext::default());

        assert_eq!(plan.assets[0].currency, "EUR");
        let errors = |notes: &[RowNote]| {
            notes
                .iter()
                .map(|note| (note.code, note.row))
                .collect::<Vec<_>>()
        };
        let expected = [
            ("currency_required", Some(2)),
            ("currency_mismatch", Some(4)),
        ];
        assert_eq!(errors(&plan.errors), expected);
        assert_eq!(errors(&plan.assets[0].errors), expected);
    }

    #[test]
    fn stored_instrument_currency_wins_over_file_order() {
        let csv = concat!(
            "Datum;Konto;Typ av transaktion;Värdepapper/beskrivning;Antal;Kurs;Belopp;Transaktionsvaluta;Courtage;Valutakurs;Instrumentvaluta;ISIN;Resultat\n",
            "2026-01-05;ISK;Köp;Synthetic Stock;5;10;-500;SEK;0;10;USD;US0000000001;\n",
            "2026-01-06;ISK;Köp;Synthetic Stock;5;100;-500;SEK;0;;SEK;US0000000001;\n",
        );
        let prepared = to_prepared(&parse_report(csv.as_bytes()).expect("synthetic report"));
        let rows: Vec<_> = prepared.mapped_rows().collect();
        let context = PlanContext {
            existing_instruments: vec![ExistingInstrument {
                id: 1,
                exchange: "AVANZA".into(),
                symbol: "US0000000001".into(),
                currency: "SEK".into(),
                isin: Some("US0000000001".into()),
            }],
            ..PlanContext::default()
        };
        let currencies = trading_currencies(&rows, &context);
        let trading_currency = currencies["US0000000001"];
        assert_eq!(trading_currency, "SEK");
        let error = currency_error(rows[0], trading_currency).expect("USD trade conflicts");
        assert_eq!(error.code, "currency_mismatch");
        assert_eq!(error.row, Some(2));
        assert!(currency_error(rows[1], trading_currency).is_none());
    }
}
