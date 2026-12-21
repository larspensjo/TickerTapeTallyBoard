use std::collections::BTreeMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::domain::{ProposedTransaction, TransactionKind};

use super::covered_period::{CoveredPeriod, ExportAccounts};

/// Instrument identity + display fields from one row.
///
/// ISIN, when present, is the stable cross-source identity; otherwise the
/// `(exchange, symbol)` pair is the identity used by Sharesight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstrumentKey {
    pub exchange: String,
    pub symbol: String,
    pub name: String,
    pub currency: String,
    pub isin: Option<String>,
}

impl InstrumentKey {
    /// Stable grouping key used by the planner and writer.
    pub fn asset_key(&self) -> String {
        match &self.isin {
            Some(isin) => isin.clone(),
            None => format!(
                "{}:{}",
                self.exchange.to_lowercase(),
                self.symbol.to_lowercase()
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareCountOrigin {
    Given,
    ComputedFromFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerShareOrigin {
    Given,
    DerivedFromCash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DividendRateOrigin {
    Given,
    SekIdentity,
    DerivedFromCash,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DividendInputs {
    pub share_count: ShareCountOrigin,
    pub per_share: PerShareOrigin,
    pub rate: DividendRateOrigin,
}

/// A row mapped to a proposed ledger transaction plus audit/warning context.
#[derive(Clone, Debug, PartialEq)]
pub struct MappedRow {
    pub source_row_number: usize,
    pub instrument: InstrumentKey,
    pub proposed: ProposedTransaction,
    pub dividend_inputs: Option<DividendInputs>,
    pub source_value: Option<Decimal>,
    /// Currency of `source_value`, persisted verbatim.
    pub source_currency: Option<String>,
    /// Free-text note persisted to `transactions.note`.
    pub note: Option<String>,
    /// True when a mapped row had a blank or non-positive FX rate that leaves
    /// base-currency values unavailable.
    pub fx_warning: bool,
}

/// A note attached to a row: a stable code plus message and optional row number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowNote {
    pub row: Option<usize>,
    pub code: &'static str,
    pub message: String,
}

/// One source row, classified into a downstream outcome.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum RowOutcome {
    Mapped(MappedRow),
    Skip {
        asset_key: Option<String>,
        kind_and_date: Option<(TransactionKind, NaiveDate)>,
        note: RowNote,
    },
    Excluded {
        asset_key: Option<String>,
        name: Option<String>,
        currency: Option<String>,
        kind_and_date: Option<(TransactionKind, NaiveDate)>,
        note: RowNote,
    },
    Error {
        asset_key: Option<String>,
        note: RowNote,
    },
}

/// Source-row classification counts, before any planner-level filtering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceKindCounts {
    pub rows: usize,
    pub buys: usize,
    pub sells: usize,
    pub splits: usize,
    pub dividends: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetSourceTally {
    pub dates: Vec<NaiveDate>,
    pub counts: SourceKindCounts,
}

/// Minimal report header used by the shared planner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanHeader {
    pub title: String,
    pub date_from: NaiveDate,
    pub date_to: NaiveDate,
    pub covered_period: Option<CoveredPeriod>,
    pub accounts: ExportAccounts,
    pub asset_source_tallies: BTreeMap<String, AssetSourceTally>,
}

/// Everything a source adapter produces for the shared planner/writer.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedImport {
    pub header: PlanHeader,
    pub counts: SourceKindCounts,
    pub outcomes: Vec<RowOutcome>,
}

impl PreparedImport {
    pub(super) fn mapped_rows(&self) -> impl Iterator<Item = &MappedRow> {
        self.outcomes.iter().filter_map(|outcome| match outcome {
            RowOutcome::Mapped(row) => Some(row),
            _ => None,
        })
    }
}

/// A parse-stage failure with optional row context and a stable code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub row: Option<usize>,
    pub code: &'static str,
    pub message: String,
}

impl ParseError {
    pub fn header(message: impl Into<String>) -> Self {
        Self {
            row: None,
            code: "header_not_found",
            message: message.into(),
        }
    }

    pub fn row(row: usize, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            row: Some(row),
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.row {
            Some(row) => write!(f, "row {row}: {} ({})", self.message, self.code),
            None => write!(f, "{} ({})", self.message, self.code),
        }
    }
}

impl std::error::Error for ParseError {}
