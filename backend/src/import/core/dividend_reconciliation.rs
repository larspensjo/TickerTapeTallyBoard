use rust_decimal::{Decimal, RoundingStrategy};
use rust_decimal_macros::dec;

use crate::domain::currency::same_currency;

use super::outcome::{
    DividendInputs, DividendRateOrigin, MappedRow, PerShareOrigin, RowNote, ShareCountOrigin,
};

// set by the pre-registered rule; the calibration group was too small to state
const TOLERANCE_RATE: Decimal = dec!(0.01);
const TOLERANCE_FLOOR: Decimal = Decimal::ONE;

pub(super) fn amount_warning(row: &MappedRow, rate: Option<Decimal>) -> Option<RowNote> {
    let inputs = row.dividend_inputs?;
    let paid = row.source_value?.abs();
    let paid_currency = row.source_currency.as_deref()?;
    let counted_from_file = inputs.share_count == ShareCountOrigin::ComputedFromFile;
    let name = &row.instrument.name;
    let date = row.proposed.trade_date;
    let (code, message) = match expected_amount(row, inputs, paid_currency, rate) {
        Some(expected) if amount_mismatches(expected.amount, paid) => {
            let share_count_note = if counted_from_file {
                "; the share count was counted from this file only"
            } else {
                ""
            };
            let working = working_text(row, expected.rate);
            let expected = money_text(expected.amount);
            let paid = money_text(paid);
            (
                "dividend_amount_mismatch",
                format!(
                    "Dividend on {name} ({date}): {working} = {expected} {paid_currency}, but {paid} {paid_currency} was paid{share_count_note}."
                ),
            )
        }
        None if counted_from_file => (
            "dividend_share_count_unverified",
            format!("The share count for {name}'s dividend on {date} was counted from this file only and could not be verified against the amount paid."),
        ),
        _ => return None,
    };
    Some(RowNote {
        row: Some(row.source_row_number),
        code,
        message,
    })
}

/// The amount the row's own inputs imply, and the rate used to convert it when the
/// conversion is worth showing (a SEK identity rate is not).
struct ExpectedAmount {
    amount: Decimal,
    rate: Option<Decimal>,
}

fn expected_amount(
    row: &MappedRow,
    inputs: DividendInputs,
    paid_currency: &str,
    rate: Option<Decimal>,
) -> Option<ExpectedAmount> {
    if inputs.per_share == PerShareOrigin::DerivedFromCash
        || inputs.rate == DividendRateOrigin::DerivedFromCash
    {
        return None;
    }

    let instrument_currency = row.proposed.currency.as_deref()?;
    let native_total =
        Decimal::from(row.proposed.quantity).checked_mul(row.proposed.dividend_per_share?)?;
    if same_currency(paid_currency, "SEK")
        && matches!(
            inputs.rate,
            DividendRateOrigin::Given | DividendRateOrigin::SekIdentity
        )
    {
        let rate = rate?;
        Some(ExpectedAmount {
            amount: native_total.checked_mul(rate)?,
            rate: (inputs.rate == DividendRateOrigin::Given).then_some(rate),
        })
    } else if same_currency(paid_currency, instrument_currency) {
        Some(ExpectedAmount {
            amount: native_total,
            rate: None,
        })
    } else {
        None
    }
}

/// "12 shares × 0.25 USD × 10.4567": the inputs behind the expected amount.
fn working_text(row: &MappedRow, rate: Option<Decimal>) -> String {
    let quantity = row.proposed.quantity;
    let noun = if quantity == 1 { "share" } else { "shares" };
    let per_share = row
        .proposed
        .dividend_per_share
        .map(|per_share| per_share.normalize())
        .unwrap_or_default();
    let currency = row.proposed.currency.as_deref().unwrap_or_default();
    let mut text = format!("{quantity} {noun} × {per_share} {currency}");
    if let Some(rate) = rate {
        text.push_str(&format!(" × {}", rate.normalize()));
    }
    text
}

/// Amounts are shown to two decimals; the comparison uses the unrounded values.
fn money_text(amount: Decimal) -> String {
    format!(
        "{:.2}",
        amount.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
    )
}

fn amount_mismatches(expected: Decimal, paid: Decimal) -> bool {
    let tolerance = (paid.abs() * TOLERANCE_RATE).max(TOLERANCE_FLOOR);
    (expected - paid).abs() > tolerance
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{ProposedTransaction, TransactionKind};
    use crate::import::core::outcome::InstrumentKey;

    fn usd_dividend(per_share: Decimal, rate: Decimal, paid: Decimal) -> MappedRow {
        MappedRow {
            source_row_number: 3,
            instrument: InstrumentKey {
                exchange: "AVANZA".into(),
                symbol: "US0000000001".into(),
                name: "Synthetic Dollar Stock".into(),
                currency: "USD".into(),
                isin: Some("US0000000001".into()),
            },
            proposed: ProposedTransaction {
                kind: TransactionKind::Dividend,
                trade_date: chrono::NaiveDate::from_ymd_opt(2026, 1, 10).unwrap(),
                quantity: 12,
                price: None,
                dividend_per_share: Some(per_share),
                currency: Some("USD".into()),
                fx_rate_to_base: Some(rate),
                brokerage_base: None,
            },
            dividend_inputs: Some(DividendInputs {
                share_count: ShareCountOrigin::ComputedFromFile,
                per_share: PerShareOrigin::Given,
                rate: DividendRateOrigin::Given,
            }),
            source_value: Some(paid),
            source_currency: Some("SEK".into()),
            note: None,
            fx_warning: false,
        }
    }

    #[test]
    fn a_mismatch_shows_its_working_rounded_to_two_decimals() {
        let row = usd_dividend(dec!(0.250), dec!(10.4567), dec!(40));
        let note = amount_warning(&row, row.proposed.fx_rate_to_base).expect("mismatch");
        assert_eq!(note.code, "dividend_amount_mismatch");
        assert_eq!(
            note.message,
            "Dividend on Synthetic Dollar Stock (2026-01-10): 12 shares × 0.25 USD × 10.4567 \
             = 31.37 SEK, but 40.00 SEK was paid; the share count was counted from this file only."
        );
        assert_eq!(money_text(dec!(31.375)), "31.38");
        assert_eq!(money_text(dec!(120)), "120.00");
    }

    #[test]
    fn residual_just_inside_the_tolerance_is_not_warned() {
        for (paid, just_inside, at_limit, just_outside) in [
            (dec!(200), dec!(1.99), dec!(2), dec!(2.01)),
            (dec!(12), dec!(0.99), dec!(1), dec!(1.01)),
        ] {
            for direction in [Decimal::ONE, Decimal::NEGATIVE_ONE] {
                assert!(!amount_mismatches(paid + direction * just_inside, paid));
                assert!(!amount_mismatches(paid + direction * at_limit, paid));
                assert!(amount_mismatches(paid + direction * just_outside, paid));
            }
        }
    }
}
