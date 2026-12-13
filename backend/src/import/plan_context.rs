use std::collections::BTreeMap;

use sqlx::SqliteConnection;

use crate::db::{instruments, transactions, RepoError};
use crate::domain::{self, ConvictionLevel, TransactionKind};
use crate::import::core::conviction_guard::{
    closing_convicted_positions, net_quantity, predicted_quantity_append, ClosingConvictedPosition,
    GuardInstrument,
};
use crate::import::core::outcome::MappedRow;
use crate::import::core::plan::{ExistingInstrument, PlanContext};

pub(crate) struct AppendContext {
    pub plan: PlanContext,
    convictions: BTreeMap<i64, ConvictionLevel>,
}

impl AppendContext {
    /// Detect existing convicted open positions the pending append would close.
    pub fn closing_positions(&self, new_rows: &[MappedRow]) -> Vec<ClosingConvictedPosition> {
        let mut guard_instruments = Vec::new();
        for existing in &self.plan.existing_instruments {
            let ledger = self.plan.existing_ledgers.get(&existing.id);
            let current_quantity = ledger.map(|l| net_quantity(l)).unwrap_or(0);

            let new_contribution: i64 = new_rows
                .iter()
                .filter(|row| existing.matches(&row.instrument))
                .map(mapped_row_quantity)
                .sum();

            guard_instruments.push(GuardInstrument {
                instrument_id: existing.id,
                asset_key: existing.asset_key(),
                symbol: existing.symbol.clone(),
                conviction: self
                    .convictions
                    .get(&existing.id)
                    .copied()
                    .unwrap_or(ConvictionLevel::Other),
                current_quantity,
                predicted_quantity: predicted_quantity_append(current_quantity, new_contribution),
            });
        }

        closing_convicted_positions(&guard_instruments)
    }
}

pub(crate) async fn load_append_context(
    conn: &mut SqliteConnection,
) -> Result<AppendContext, RepoError> {
    let rows = instruments::list_in_tx(conn).await?;
    let mut existing_instruments = Vec::with_capacity(rows.len());
    let mut existing_ledgers = BTreeMap::new();
    let mut convictions = BTreeMap::new();

    for row in rows {
        if let Some(conviction) = ConvictionLevel::from_db_str(&row.conviction) {
            convictions.insert(row.id, conviction);
        }
        existing_instruments.push(ExistingInstrument {
            id: row.id,
            exchange: row.exchange,
            symbol: row.symbol,
            currency: row.currency,
            isin: row.isin,
        });
        existing_ledgers.insert(
            row.id,
            transactions::ledger_for_instrument_in_tx(conn, row.id).await?,
        );
    }

    Ok(AppendContext {
        plan: PlanContext {
            existing_instruments,
            existing_ledgers,
            max_existing_id: transactions::max_id_in_tx(conn).await?,
        },
        convictions,
    })
}

/// Signed quantity a mapped row contributes to a position (0 for dividends).
/// Commit rejects invalid rows before this check. Preview treats them as non-contributors.
fn mapped_row_quantity(row: &MappedRow) -> i64 {
    if row.proposed.kind == TransactionKind::Dividend {
        return 0;
    }
    domain::validate(&row.proposed).unwrap_or(0)
}
