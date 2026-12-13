//! Library surface for the TickerTapeTallyBoard backend.
//!
//! `main.rs` is a thin wrapper over this crate; `examples/` and `tests/`
//! reuse these modules instead of duplicating logic.

pub mod api;
pub mod app;
pub mod clock;
pub mod config;
pub mod data_revision;
pub mod db;
pub mod demo;
pub mod domain;
pub mod engine_logging;
pub mod import;
pub mod ledger;
pub mod ledger_analysis;
pub mod ledger_writes;
pub mod market_data;
mod mode;
pub mod providers;
pub mod startup_error;
pub mod state;

#[cfg(test)]
pub(crate) mod test_support;
