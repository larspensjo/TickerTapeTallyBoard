use axum::http::StatusCode;
use rust_decimal::Decimal;
use sqlx::SqlitePool;

use super::LedgerWrite;
use crate::{
    api::ApiError,
    db::{
        instruments::{self, InstrumentRow},
        transactions::{self, NewTransaction, TransactionRow},
    },
    domain::{
        self, currency::same_currency, LedgerTransaction, ProposedTransaction, TransactionKind,
    },
};

const PROSPECTIVE_TRANSACTION_ID: i64 = i64::MAX;

pub(crate) struct TransactionWriteRequest {
    pub instrument_id: i64,
    pub signed_quantity: i64,
    pub proposed: ProposedTransaction,
    pub note: Option<String>,
}

pub(crate) async fn create_transaction(
    pool: &SqlitePool,
    request: TransactionWriteRequest,
) -> Result<TransactionRow, ApiError> {
    let TransactionWriteRequest {
        instrument_id,
        signed_quantity,
        proposed,
        note,
    } = request;
    let mut write = LedgerWrite::begin(
        pool,
        format!("create transaction for instrument {instrument_id}"),
    )
    .await?;
    let instrument = instruments::find_in_tx(write.conn(), instrument_id)
        .await?
        .ok_or_else(|| ApiError::not_found("instrument", instrument_id))?;
    assert_currency_matches(&proposed, &instrument)?;

    let prospective = ledger_transaction(PROSPECTIVE_TRANSACTION_ID, signed_quantity, &proposed);
    let ledger = transactions::ledger_for_instrument_in_tx(write.conn(), instrument_id).await?;
    assert_ledger_valid(ledger, None, Some(prospective))?;

    let new = new_transaction(
        instrument_id,
        signed_quantity,
        &proposed,
        transaction_currency(&proposed, &instrument),
        note,
    );
    let row = transactions::insert_manual_in_tx(write.conn(), &new).await?;
    write.commit().await?;
    Ok(row)
}

pub(crate) async fn replace_transaction(
    pool: &SqlitePool,
    id: i64,
    request: TransactionWriteRequest,
) -> Result<TransactionRow, ApiError> {
    let TransactionWriteRequest {
        instrument_id,
        signed_quantity,
        proposed,
        note,
    } = request;
    let mut write = LedgerWrite::begin(pool, format!("replace transaction {id}")).await?;
    let existing = transactions::find_in_tx(write.conn(), id)
        .await?
        .ok_or_else(|| ApiError::not_found("transaction", id))?;
    let instrument = instruments::find_in_tx(write.conn(), instrument_id)
        .await?
        .ok_or_else(|| ApiError::not_found("instrument", instrument_id))?;
    assert_currency_matches(&proposed, &instrument)?;

    let edited = ledger_transaction(id, signed_quantity, &proposed);
    let ledger = transactions::ledger_for_instrument_in_tx(write.conn(), instrument_id).await?;
    assert_ledger_valid(ledger, Some(id), Some(edited))?;
    if existing.instrument_id != instrument_id {
        let ledger =
            transactions::ledger_for_instrument_in_tx(write.conn(), existing.instrument_id).await?;
        assert_ledger_valid(ledger, Some(id), None)?;
    }

    let new = new_transaction(
        instrument_id,
        signed_quantity,
        &proposed,
        transaction_currency(&proposed, &instrument),
        note,
    );
    let row = transactions::replace_in_tx(write.conn(), id, &new).await?;
    write.commit().await?;
    Ok(row)
}

pub(crate) async fn delete_transaction(pool: &SqlitePool, id: i64) -> Result<(), ApiError> {
    let mut write = LedgerWrite::begin(pool, format!("delete transaction {id}")).await?;
    let existing = transactions::find_in_tx(write.conn(), id)
        .await?
        .ok_or_else(|| ApiError::not_found("transaction", id))?;
    let ledger =
        transactions::ledger_for_instrument_in_tx(write.conn(), existing.instrument_id).await?;
    assert_ledger_valid(ledger, Some(id), None)?;

    let deleted = transactions::delete_in_tx(write.conn(), id).await?;
    if deleted == 0 {
        return Err(ApiError::not_found("transaction", id));
    }

    write.commit().await
}

/// Re-derive the instrument's ledger with the proposed change applied.
fn assert_ledger_valid(
    mut ledger: Vec<LedgerTransaction>,
    exclude_id: Option<i64>,
    extra: Option<LedgerTransaction>,
) -> Result<(), ApiError> {
    if let Some(excluded) = exclude_id {
        ledger.retain(|tx| tx.id != excluded);
    }
    if let Some(extra) = extra {
        ledger.push(extra);
    }
    ledger.sort_by_key(|tx| (tx.trade_date, tx.id));
    domain::derive_position(&ledger).map_err(|error| {
        let transaction_id = (error.transaction_id() != PROSPECTIVE_TRANSACTION_ID)
            .then_some(error.transaction_id());
        ApiError::from_ledger_error(error, transaction_id)
    })?;
    Ok(())
}

fn ledger_transaction(
    id: i64,
    signed_quantity: i64,
    proposed: &ProposedTransaction,
) -> LedgerTransaction {
    LedgerTransaction {
        id,
        trade_date: proposed.trade_date,
        kind: proposed.kind,
        quantity: signed_quantity,
        price: proposed.price,
        dividend_per_share: proposed.dividend_per_share,
        fx_rate_to_base: proposed.fx_rate_to_base,
        brokerage_base: proposed.brokerage_base.unwrap_or(Decimal::ZERO),
    }
}

fn new_transaction(
    instrument_id: i64,
    signed_quantity: i64,
    proposed: &ProposedTransaction,
    currency: Option<String>,
    note: Option<String>,
) -> NewTransaction {
    // Store the shares eligible for the dividend so income calculations have the count.
    let db_quantity = if proposed.kind == TransactionKind::Dividend {
        proposed.quantity
    } else {
        signed_quantity
    };
    NewTransaction {
        instrument_id,
        kind: proposed.kind,
        trade_date: proposed.trade_date,
        quantity: db_quantity,
        price: proposed.price,
        dividend_per_share: proposed.dividend_per_share,
        currency,
        fx_rate_to_base: proposed.fx_rate_to_base,
        brokerage: proposed.brokerage_base,
        note,
    }
}

/// Compare the currencies of trades and dividends with the instrument's currency.
/// Holdings label native cost basis with the instrument currency, so a mismatch
/// would present mixed-currency totals as if they were all one currency. Split
/// rows carry no currency and are always accepted here.
fn assert_currency_matches(
    proposed: &ProposedTransaction,
    instrument: &InstrumentRow,
) -> Result<(), ApiError> {
    if !matches!(
        proposed.kind,
        TransactionKind::Buy | TransactionKind::Sell | TransactionKind::Dividend
    ) {
        return Ok(());
    }
    if let Some(currency) = proposed.currency.as_deref() {
        if !same_currency(currency, &instrument.currency) {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "currency_mismatch",
                format!(
                    "transaction currency {currency} does not match instrument currency {}",
                    instrument.currency
                ),
            ));
        }
    }
    Ok(())
}

fn transaction_currency(
    proposed: &ProposedTransaction,
    instrument: &InstrumentRow,
) -> Option<String> {
    if matches!(
        proposed.kind,
        TransactionKind::Buy | TransactionKind::Sell | TransactionKind::Dividend
    ) {
        Some(instrument.currency.clone())
    } else {
        proposed.currency.clone()
    }
}
