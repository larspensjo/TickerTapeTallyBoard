use std::collections::BTreeMap;
use std::str::FromStr;

use rust_decimal::Decimal;
use sqlx::sqlite::{SqliteConnection, SqlitePool};

use crate::db::{instruments, transactions::TransactionRow, RepoError};
use crate::domain::ConvictionLevel;
use crate::import::core::conviction_guard::{
    closing_convicted_positions, ClosingConvictedPosition,
};
use crate::import::core::plan::{ExistingInstrument, PlanContext};
use crate::import::core::refresh_diff::{BatchRow, OtherRow, RefreshInputs, StoredRow};
use crate::import::core::refresh_plan::RefreshPlan;

pub(crate) struct RefreshContext {
    pub plan: PlanContext,
    pub inputs: RefreshInputs,
    convictions: BTreeMap<i64, ConvictionLevel>,
}

impl RefreshContext {
    pub fn closing_positions(&self, plan: &RefreshPlan) -> Vec<ClosingConvictedPosition> {
        let Some(diff) = plan.changes.as_ref().ok() else {
            return Vec::new();
        };
        let mut ids_by_key = BTreeMap::new();
        for kept in &diff.kept {
            ids_by_key.insert(kept.asset_key.as_str(), kept.row.0.instrument_id);
        }
        for removal in &diff.removals {
            ids_by_key.insert(removal.asset_key.as_str(), removal.row.0.instrument_id);
        }
        for insert in &diff.inserts {
            if let Some(id) = insert.instrument_id {
                ids_by_key.insert(insert.asset_key.as_str(), id);
            }
        }
        let instruments = diff
            .predicted_ledgers
            .keys()
            .filter_map(|key| {
                let id = ids_by_key.get(key.as_str())?;
                let instrument = self
                    .plan
                    .existing_instruments
                    .iter()
                    .find(|row| row.id == *id)?;
                let conviction = self
                    .convictions
                    .get(id)
                    .copied()
                    .unwrap_or(ConvictionLevel::Other);
                let current = self
                    .plan
                    .existing_ledgers
                    .get(id)
                    .map_or(&[][..], Vec::as_slice);
                plan.guard_instrument(key, instrument, conviction, current)
            })
            .collect::<Vec<_>>();
        closing_convicted_positions(&instruments)
    }
}

pub(crate) async fn load_refresh_context_in_tx(
    conn: &mut SqliteConnection,
    batch_id: i64,
) -> Result<RefreshContext, RepoError> {
    let rows = instruments::list_in_tx(conn).await?;
    let inputs = load_refresh_inputs_in_tx(conn, batch_id).await?;
    let mut existing_ledgers = BTreeMap::<_, Vec<_>>::new();
    for row in inputs
        .batch_rows
        .iter()
        .map(|row| &row.0)
        .chain(inputs.other_rows.iter().map(|row| &row.0))
    {
        existing_ledgers
            .entry(row.instrument_id)
            .or_default()
            .push(row.ledger.clone());
    }
    for ledger in existing_ledgers.values_mut() {
        ledger.sort_by_key(|row| (row.trade_date, row.id));
    }

    Ok(RefreshContext {
        plan: PlanContext {
            existing_instruments: rows
                .iter()
                .map(|row| ExistingInstrument {
                    id: row.id,
                    exchange: row.exchange.clone(),
                    symbol: row.symbol.clone(),
                    currency: row.currency.clone(),
                    isin: row.isin.clone(),
                })
                .collect(),
            existing_ledgers,
            max_existing_id: inputs.max_existing_id,
        },
        inputs,
        convictions: rows
            .iter()
            .filter_map(|row| {
                ConvictionLevel::from_db_str(&row.conviction).map(|conviction| (row.id, conviction))
            })
            .collect(),
    })
}

// Include ledgers with no rows in the replaced batch: a mapped row may match a
// transaction in any existing instrument. Reading all ids also gives the global
// maximum for provisional ids in the same snapshot.
const LOAD_SQL: &str =
    "SELECT id, instrument_id, type, trade_date, quantity, price, dividend_per_share, currency, \
    fx_rate_to_base, brokerage, brokerage_currency, source_value, source_currency, note, \
    import_batch_id FROM transactions ORDER BY id";

pub async fn load_refresh_inputs(
    pool: &SqlitePool,
    batch_id: i64,
) -> Result<RefreshInputs, RepoError> {
    let mut conn = pool.acquire().await?;
    load_refresh_inputs_in_tx(&mut conn, batch_id).await
}

pub async fn load_refresh_inputs_in_tx(
    conn: &mut SqliteConnection,
    batch_id: i64,
) -> Result<RefreshInputs, RepoError> {
    let rows = sqlx::query_as::<_, TransactionRow>(LOAD_SQL)
        .fetch_all(conn)
        .await?;
    let mut inputs = RefreshInputs {
        batch_id,
        max_existing_id: rows.last().map_or(0, |row| row.id),
        ..RefreshInputs::default()
    };
    for row in rows {
        let ledger = row.to_ledger()?;
        let stored = StoredRow {
            instrument_id: row.instrument_id,
            brokerage: row.brokerage.map(|_| ledger.brokerage_base),
            ledger,
            currency: row.currency,
            brokerage_currency: row.brokerage_currency,
            source_value: row
                .source_value
                .as_deref()
                .map(Decimal::from_str)
                .transpose()
                .map_err(|error| {
                    RepoError::Decode(format!(
                        "transaction {} has invalid source_value: {error}",
                        row.id
                    ))
                })?,
            source_currency: row.source_currency,
            note: row.note,
            import_batch_id: row.import_batch_id,
        };
        if stored.import_batch_id == Some(batch_id) {
            inputs.batch_rows.push(BatchRow(stored));
        } else {
            inputs.other_rows.push(OtherRow(stored));
        }
    }
    Ok(inputs)
}

#[cfg(test)]
mod tests;
