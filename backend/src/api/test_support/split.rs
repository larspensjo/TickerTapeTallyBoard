//! Five SEK shares bought June 1, with a possible 2:1 split on June 15.

use super::{instrument, send, AppState};
use crate::clock::Clock;
use crate::db::{prices, provider_symbols};
use crate::providers::MarketDataProvider;
use axum::http::StatusCode;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::{json, Value};

pub const BEFORE: &str = "2026-06-12T20:00:00Z";
pub const AFTER: &str = "2026-06-16T20:00:00Z";

fn june(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 6, day).expect("fixture date")
}

pub async fn state() -> AppState {
    AppState::for_tests()
        .await
        .with_clock(Clock::fixed(june(16)))
}

async fn post_transaction(state: &AppState, body: Value) {
    let (status, response) = send(state, "POST", "/api/transactions", body).await;
    assert_eq!(status, StatusCode::CREATED, "{response}");
}

pub struct Holding {
    pub id: i64,
    symbol: &'static str,
    provider: MarketDataProvider,
}

impl Holding {
    pub async fn buy(
        state: &AppState,
        symbol: &'static str,
        price: &str,
        provider: MarketDataProvider,
    ) -> Self {
        let id = instrument(state, symbol, "STO", "SEK").await;
        post_transaction(
            state,
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                   "quantity":5,"price":price,"currency":"SEK","fx_rate_to_base":"1"}),
        )
        .await;
        provider_symbols::upsert(
            &state.pool,
            &provider_symbols::NewProviderSymbol {
                instrument_id: id,
                provider,
                provider_symbol: symbol.to_owned(),
                asset_class: None,
                currency: Some("SEK".to_owned()),
                enabled: true,
                created_at: BEFORE.to_owned(),
                updated_at: BEFORE.to_owned(),
            },
        )
        .await
        .expect("enable close source");
        Self {
            id,
            symbol,
            provider,
        }
    }

    pub async fn split(&self, state: &AppState) {
        post_transaction(
            state,
            json!({"instrument_id":self.id,"type":"Split","trade_date":"2026-06-15",
                   "quantity":5}),
        )
        .await;
    }

    pub async fn close(&self, state: &AppState, day: u32, price: i64, fetched_at: &str) -> i64 {
        prices::upsert(
            &state.pool,
            &prices::NewPrice {
                instrument_id: self.id,
                provider: self.provider,
                provider_symbol: self.symbol.to_owned(),
                date: june(day),
                close: Decimal::from(price),
                currency: "SEK".to_owned(),
                fetched_at: fetched_at.to_owned(),
            },
        )
        .await
        .expect("store close")
        .id
    }
}

pub async fn before_refresh() -> (AppState, Holding) {
    let state = state().await;
    let holding = Holding::buy(&state, "ZZCARRY", "80", MarketDataProvider::Yahoo).await;
    holding.close(&state, 12, 100, BEFORE).await;
    holding.split(&state).await;
    (state, holding)
}
