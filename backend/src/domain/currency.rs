/// The main currency of a recognised quotation sub-unit.
pub(crate) fn subunit_of(code: &str) -> Option<&'static str> {
    match code.trim() {
        "GBp" => Some("GBP"),
        "ZAc" | "ZAC" => Some("ZAR"),
        "ILA" => Some("ILS"),
        code if code.eq_ignore_ascii_case("GBX") => Some("GBP"),
        _ => None,
    }
}

pub(crate) fn same_currency(a: &str, b: &str) -> bool {
    match (subunit_of(a), subunit_of(b)) {
        (None, None) => a.trim().eq_ignore_ascii_case(b.trim()),
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuoteCheck {
    Accept,
    SubUnit,
    Mismatch,
}

pub(crate) fn quote_check(quoted: &str, instrument_currency: &str) -> QuoteCheck {
    if subunit_of(quoted).is_some() || subunit_of(instrument_currency).is_some() {
        QuoteCheck::SubUnit
    } else if same_currency(quoted, instrument_currency) {
        QuoteCheck::Accept
    } else {
        QuoteCheck::Mismatch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subunit_codes_are_recognised() {
        for (code, main_unit) in [
            ("GBp", "GBP"),
            ("GBX", "GBP"),
            ("gbx", "GBP"),
            ("gBx", "GBP"),
            (" GBp ", "GBP"),
            ("ZAc", "ZAR"),
            ("ZAC", "ZAR"),
            ("ILA", "ILS"),
        ] {
            assert_eq!(subunit_of(code), Some(main_unit), "{code:?}");
        }
        for code in ["GBP", "ZAR", "ILS", "gbp", "usd"] {
            assert_eq!(subunit_of(code), None, "{code:?}");
        }
    }

    #[test]
    fn same_currency_ignores_case_and_padding_for_main_units() {
        assert!(same_currency(" usd ", "USD"));
    }

    #[test]
    fn a_subunit_never_equals_its_main_unit() {
        assert!(!same_currency("GBp", "GBP"));
        assert!(same_currency("GBp", "GBX"));
    }
}
