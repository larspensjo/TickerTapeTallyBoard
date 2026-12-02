use std::collections::BTreeSet;

use chrono::NaiveDate;

use crate::domain::TransactionKind;

use super::outcome::{PreparedImport, RowOutcome};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoveredPeriod {
    pub first: NaiveDate,
    pub last: NaiveDate,
}

impl CoveredPeriod {
    pub fn from_bounds(first: Option<NaiveDate>, last: Option<NaiveDate>) -> Option<Self> {
        Some(Self {
            first: first?,
            last: last?,
        })
    }

    pub fn contains(self, date: NaiveDate) -> bool {
        (self.first..=self.last).contains(&date)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportAccounts {
    pub names: BTreeSet<String>,
    pub blank_seen: bool,
    pub column_present: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadableRow {
    pub asset_key: String,
    pub kind: TransactionKind,
    pub trade_date: NaiveDate,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportScope {
    pub period: Option<CoveredPeriod>,
    pub accounts: ExportAccounts,
    pub mentioned: BTreeSet<String>,
    pub unreadable: Vec<UnreadableRow>,
    kinds: BTreeSet<&'static str>,
}

impl ExportScope {
    /// The caller supplies the unfiltered import so selection cannot change
    /// the coverage of the file.
    pub fn from_prepared(prepared: &PreparedImport) -> Self {
        let mut scope = Self {
            period: prepared.header.covered_period,
            accounts: prepared.header.accounts.clone(),
            ..Self::default()
        };
        for outcome in &prepared.outcomes {
            match outcome {
                RowOutcome::Mapped(row) => {
                    scope.kinds.insert(row.proposed.kind.as_db_str());
                    scope.mentioned.insert(row.instrument.asset_key());
                }
                RowOutcome::Skip {
                    asset_key,
                    kind_and_date: Some((kind, trade_date)),
                    ..
                }
                | RowOutcome::Excluded {
                    asset_key,
                    kind_and_date: Some((kind, trade_date)),
                    ..
                } => {
                    scope.kinds.insert(kind.as_db_str());
                    if let Some(asset_key) = asset_key {
                        scope.mentioned.insert(asset_key.clone());
                        scope.unreadable.push(UnreadableRow {
                            asset_key: asset_key.clone(),
                            kind: *kind,
                            trade_date: *trade_date,
                        });
                    }
                }
                _ => {}
            }
        }
        scope
    }

    pub fn has_kind(&self, kind: TransactionKind) -> bool {
        self.kinds.contains(kind.as_db_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshRefusal {
    NoDatedRows,
    NoTrades,
    AccountUnclear,
}

impl RefreshRefusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::NoDatedRows => "refresh_no_dated_rows",
            Self::NoTrades => "refresh_no_trades",
            Self::AccountUnclear => "refresh_account_unclear",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NoDatedRows => "A refresh requires an export with dated rows.",
            Self::NoTrades => "A refresh requires an export with at least one buy or sell.",
            Self::AccountUnclear => "Every row in a refresh export must name the same account.",
        }
    }
}

pub fn refresh_refusal(scope: &ExportScope) -> Option<RefreshRefusal> {
    if scope.period.is_none() {
        return Some(RefreshRefusal::NoDatedRows);
    }
    if !scope.has_kind(TransactionKind::Buy) && !scope.has_kind(TransactionKind::Sell) {
        return Some(RefreshRefusal::NoTrades);
    }
    let accounts = &scope.accounts;
    if !accounts.column_present || accounts.blank_seen || accounts.names.len() != 1 {
        return Some(RefreshRefusal::AccountUnclear);
    }
    None
}

#[cfg(test)]
mod tests;
