use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::{RefreshDiff, RefreshInsert, RemovalReason, SettlementFill, StoredRow};

impl RefreshDiff {
    /// Stable digest of the proposed writes that affect stored rows. Provisional
    /// ids and source line numbers are only used to locate the paired insert.
    pub fn change_token(&self) -> Option<String> {
        if self.removals.is_empty() && self.fills.is_empty() {
            return None;
        }
        let inserts_by_source_row: BTreeMap<_, _> = self
            .inserts
            .iter()
            .map(|insert| (insert.row.source_row_number, insert))
            .collect();
        let mut removals: Vec<_> = self.removals.iter().collect();
        removals.sort_by_key(|removal| removal.row.0.ledger.id);
        let removals: Vec<_> = removals
            .into_iter()
            .map(|removal| match removal.reason {
                RemovalReason::NotInExport => json!(["remove", stored_fields(&removal.row.0)]),
                RemovalReason::Redated { new_source_row, .. } => json!([
                    "redate",
                    stored_fields(&removal.row.0),
                    insert_fields(inserts_by_source_row[&new_source_row]),
                ]),
            })
            .collect();
        let mut fills: Vec<_> = self.fills.iter().collect();
        fills.sort_by_key(|fill| fill.row.0.ledger.id);
        let fills: Vec<_> = fills.into_iter().map(fill_fields).collect();
        let payload = json!([self.batch_id, self.excluded, removals, fills]);
        Some(crate::import::raw_file_hash(payload.to_string().as_bytes()))
    }
}

fn stored_fields(row: &StoredRow) -> Value {
    let ledger = &row.ledger;
    json!([
        ledger.id,
        row.instrument_id,
        ledger.kind.as_db_str(),
        ledger.trade_date,
        ledger.quantity,
        ledger.price.map(|value| value.to_string()),
        ledger.dividend_per_share.map(|value| value.to_string()),
        row.currency,
        ledger.fx_rate_to_base.map(|value| value.to_string()),
        row.brokerage.map(|value| value.to_string()),
        row.brokerage_currency,
        row.source_value.map(|value| value.to_string()),
        row.source_currency,
        row.note,
        row.import_batch_id,
    ])
}

fn insert_fields(insert: &RefreshInsert) -> Value {
    let row = &insert.row;
    let proposed = &row.proposed;
    json!([
        insert.instrument_id,
        proposed.kind.as_db_str(),
        proposed.trade_date,
        super::stored_quantity(proposed),
        proposed.price.map(|value| value.to_string()),
        proposed.dividend_per_share.map(|value| value.to_string()),
        proposed.currency,
        proposed.fx_rate_to_base.map(|value| value.to_string()),
        proposed.brokerage_base.map(|value| value.to_string()),
        proposed.brokerage_base.map(|_| "SEK"),
        row.source_value.map(|value| value.to_string()),
        row.source_currency,
        row.note,
    ])
}

fn fill_fields(fill: &SettlementFill) -> Value {
    json!([
        stored_fields(&fill.row.0),
        fill.fx_rate_to_base.to_string(),
        fill.source_value.map(|value| value.to_string()),
        fill.source_currency,
        fill.brokerage.map(|value| value.to_string()),
        fill.brokerage_currency,
    ])
}
