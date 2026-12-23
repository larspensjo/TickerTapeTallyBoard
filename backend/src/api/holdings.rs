use axum::extract::{Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::api::conviction_target::{build_conviction_target, ConvictionTargetResponse};
use crate::api::error::ApiError;
use crate::api::instruments::InstrumentResponse;
use crate::api::valuation::{
    gain_percent_string, money_string, serialize_availability, AvailabilityResponse,
};
use crate::api::valued_holdings::{load_valued_holdings, ValuedOpenHolding};
use crate::domain::{derive_targets, BaseCostBasis, Position, UnavailableReason};
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct HoldingResponse {
    pub instrument: InstrumentResponse,
    pub quantity: i64,
    pub cost_basis_native: Option<String>,
    pub average_cost_native: Option<String>,
    pub base: Option<BaseResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valuation: Option<ValuationField>,
    pub conviction_target: ConvictionTargetResponse,
    pub row_kind: HoldingRowKind,
    pub fundamentals: super::fundamentals::HoldingsFundamentals,
}

#[derive(Debug, Serialize)]
pub struct HoldingsResponse {
    pub holdings: Vec<HoldingResponse>,
    pub hidden_watchlist_pool_count: usize,
    pub data_revision: String,
}

#[derive(Debug, Deserialize)]
pub struct HoldingsQuery {
    #[serde(default)]
    pub include_watchlist: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldingRowKind {
    Open,
    Watchlist,
}

#[derive(Debug, Serialize)]
pub struct ValuationField {
    pub market_value_base: AvailabilityResponse,
    pub unrealized_gain_base: AvailabilityResponse,
    pub unrealized_gain_percent: AvailabilityResponse,
    pub day_change_base: AvailabilityResponse,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BaseResponse {
    Available {
        cost_basis_base: String,
        average_cost_base: String,
        fee_component_base: String,
    },
    Unavailable {
        reasons: Vec<ReasonResponse>,
    },
}

#[derive(Debug, Serialize)]
pub struct ReasonResponse {
    pub code: &'static str,
    pub transaction_id: i64,
}

impl HoldingResponse {
    fn build(
        instrument: &crate::db::instruments::InstrumentRow,
        position: &Position,
        valuation: Option<ValuationField>,
        conviction_target: ConvictionTargetResponse,
        fundamentals: super::fundamentals::HoldingsFundamentals,
        tickers: &crate::db::instrument_tickers::TickerMap,
    ) -> Result<Self, ApiError> {
        let (cost_basis_native, average_cost_native, base, row_kind) = if position.quantity == 0 {
            (None, None, None, HoldingRowKind::Watchlist)
        } else {
            let base = match &position.base {
                BaseCostBasis::Available {
                    cost_basis_base,
                    fee_component_base,
                } => Some(BaseResponse::Available {
                    cost_basis_base: money_string(*cost_basis_base),
                    average_cost_base: position
                        .average_cost_base()
                        .ok_or_else(|| ApiError::internal("available base without average"))
                        .map(money_string)?,
                    fee_component_base: money_string(*fee_component_base),
                }),
                BaseCostBasis::Unavailable { reasons } => Some(BaseResponse::Unavailable {
                    reasons: reasons
                        .iter()
                        .map(|reason| match reason {
                            UnavailableReason::MissingFx { transaction_id } => ReasonResponse {
                                code: "missing_fx",
                                transaction_id: *transaction_id,
                            },
                        })
                        .collect(),
                }),
            };
            (
                Some(money_string(position.cost_basis_native)),
                Some(
                    position
                        .average_cost_native()
                        .ok_or_else(|| ApiError::internal("holding with non-positive quantity"))
                        .map(money_string)?,
                ),
                base,
                HoldingRowKind::Open,
            )
        };

        Ok(Self {
            instrument: InstrumentResponse::from_row(instrument, tickers)?,
            quantity: position.quantity,
            cost_basis_native,
            average_cost_native,
            base,
            valuation,
            conviction_target,
            row_kind,
            fundamentals,
        })
    }
}

/// Reads that a write overlaps are repeated this many times in all.
const COHERENT_READ_ATTEMPTS: usize = 3;

pub async fn list(
    State(state): State<AppState>,
    Query(query): Query<HoldingsQuery>,
) -> Result<Json<HoldingsResponse>, ApiError> {
    let mut data_revision = current_revision(&state).await?;
    let mut attempt = 1;
    loop {
        let valuation_date = state.clock.today();
        let valued_holdings = load_valued_holdings(&state.pool, valuation_date).await?;
        let (holdings, hidden_watchlist_pool_count) = build_holdings(
            &state.pool,
            &state.clock,
            valuation_date,
            valued_holdings,
            query.include_watchlist,
        )
        .await?;
        // Older values must never carry a newer revision: a client would take
        // them for the outcome of a later change. If writes keep coming, the
        // revision from before the read is the safe one to name.
        let after = current_revision(&state).await?;
        if after == data_revision || attempt == COHERENT_READ_ATTEMPTS {
            return Ok(Json(HoldingsResponse {
                holdings,
                hidden_watchlist_pool_count,
                data_revision,
            }));
        }
        data_revision = after;
        attempt += 1;
    }
}

async fn current_revision(state: &AppState) -> Result<String, ApiError> {
    state
        .revision
        .current()
        .await
        .map_err(|error| ApiError::internal(format!("could not read data revision: {error}")))
}

pub(super) async fn build_holdings(
    pool: &sqlx::SqlitePool,
    clock: &crate::clock::Clock,
    valuation_date: chrono::NaiveDate,
    valued_holdings: Vec<ValuedOpenHolding>,
    include_watchlist: bool,
) -> Result<(Vec<HoldingResponse>, usize), ApiError> {
    let tickers = crate::db::instrument_tickers::list(pool).await?;
    let target_inputs: Vec<_> = valued_holdings
        .iter()
        .map(ValuedOpenHolding::conviction_target_input)
        .collect();

    // Derive targets once for the whole eligible pool, then attach in order.
    let targets = derive_targets(&target_inputs);
    let hidden_watchlist_pool_count = if include_watchlist {
        0
    } else {
        valued_holdings
            .iter()
            .zip(targets.iter())
            .filter(|(holding, output)| {
                holding.position.quantity == 0
                    && matches!(
                        output.status,
                        crate::domain::TargetStatus::Below
                            | crate::domain::TargetStatus::OnTarget
                            | crate::domain::TargetStatus::Above
                    )
            })
            .count()
    };
    let mut holdings = Vec::new();
    for (holding, output) in valued_holdings
        .into_iter()
        .zip(targets.iter())
        .filter(|(holding, _)| include_watchlist || holding.position.quantity > 0)
    {
        let fundamentals =
            super::fundamentals::load_holdings(pool, &holding, valuation_date, clock).await?;
        let valuation = holding.valuation.as_ref().map(valuation_field_from_holding);
        holdings.push(HoldingResponse::build(
            &holding.instrument,
            &holding.position,
            valuation,
            build_conviction_target(output, &holding.market_value_reasons()),
            fundamentals,
            &tickers,
        )?);
    }

    Ok((holdings, hidden_watchlist_pool_count))
}

fn valuation_field_from_holding(valued_holding: &crate::domain::ValuedHolding) -> ValuationField {
    ValuationField {
        market_value_base: serialize_availability(&valued_holding.market_value_base, |v| {
            money_string(*v)
        }),
        unrealized_gain_base: serialize_availability(&valued_holding.unrealized_gain_base, |v| {
            money_string(*v)
        }),
        unrealized_gain_percent: serialize_availability(
            &valued_holding.unrealized_gain_percent,
            gain_percent_string,
        ),
        day_change_base: serialize_availability(&valued_holding.day_change_base, |v| {
            money_string(*v)
        }),
    }
}

#[cfg(test)]
mod tests {
    use crate::api::test_support::{
        holdings_by_symbol, instrument, seed_valued, send, set_conviction, split,
    };
    use crate::state::AppState;
    use axum::http::StatusCode;
    use serde_json::{json, Value};

    #[tokio::test]
    async fn holding_reports_weighted_average_and_base_cost() {
        let state = AppState::for_tests().await;
        let id = instrument(&state, "MSFT", "NASDAQ", "USD").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-12",
                   "quantity":10,"price":"12.50","currency":"USD","fx_rate_to_base":"10.0","brokerage":"9.60"}),
        )
        .await;

        let (status, holdings) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        let holding = &holdings["holdings"].as_array().expect("array")[0];
        assert_eq!(holding["quantity"], 10);
        assert_eq!(holding["average_cost_native"], "12.50");
        assert_eq!(holding["cost_basis_native"], "125.00");
        assert_eq!(holding["base"]["status"], "available");
        assert_eq!(holding["base"]["cost_basis_base"], "1259.60");
        assert_eq!(holding["base"]["average_cost_base"], "125.96");
        assert_eq!(holding["base"]["fee_component_base"], "9.60");
    }

    #[tokio::test]
    async fn split_rescales_average_in_holdings() {
        let state = AppState::for_tests().await;
        let id = instrument(&state, "NOW", "NYSE", "USD").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                   "quantity":10,"price":"120","currency":"USD","fx_rate_to_base":"1"}),
        )
        .await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Split","trade_date":"2026-06-02","quantity":10}),
        )
        .await;

        let (status, holdings) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        let holding = &holdings["holdings"].as_array().expect("array")[0];
        assert_eq!(holding["quantity"], 20);
        assert_eq!(holding["average_cost_native"], "60.00");
    }

    #[tokio::test]
    async fn manual_sek_buy_without_rate_has_available_cost_basis() {
        let state = AppState::for_tests()
            .await
            .with_clock(crate::clock::Clock::fixed("2026-06-03".parse().unwrap()));
        let id = instrument(&state, "EVO", "STO", "SEK").await;
        let (status, created) = send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                   "quantity":3,"price":"100","currency":"SEK"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{created}");

        let holdings = holdings_by_symbol(&state).await;
        let base = &holdings["EVO"]["base"];
        assert_eq!(base["status"], "available", "SEK buy cost basis: {base}");
        assert_eq!(base["cost_basis_base"], "300.00");
        assert!(base.get("reasons").is_none());
    }

    #[tokio::test]
    async fn missing_fx_reports_unavailable_base_with_reason() {
        let state = AppState::for_tests().await;
        let id = instrument(&state, "ASML", "EURONEXT", "EUR").await;
        let (_, created) = send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                   "quantity":5,"price":"600","currency":"EUR"}),
        )
        .await;
        let tx_id = created["id"].as_i64().expect("id");

        let (status, holdings) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        let holding = &holdings["holdings"].as_array().expect("array")[0];
        assert_eq!(holding["average_cost_native"], "600.00");
        assert_eq!(holding["base"]["status"], "unavailable");
        assert_eq!(holding["base"]["reasons"][0]["code"], "missing_fx");
        assert_eq!(holding["base"]["reasons"][0]["transaction_id"], tx_id);
    }

    #[tokio::test]
    async fn closed_position_is_omitted() {
        let state = AppState::for_tests().await;
        let id = instrument(&state, "MSFT", "NASDAQ", "USD").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                   "quantity":10,"price":"100","currency":"USD"}),
        )
        .await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Sell","trade_date":"2026-06-02",
                   "quantity":10,"price":"100","currency":"USD"}),
        )
        .await;

        let (status, holdings) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(holdings["holdings"].as_array().expect("array").len(), 0);
    }

    #[tokio::test]
    async fn partial_sell_formats_derived_money_to_two_decimals() {
        let state = AppState::for_tests().await;
        let id = instrument(&state, "MSFT", "NASDAQ", "USD").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                   "quantity":3,"price":"100","currency":"USD","fx_rate_to_base":"10"}),
        )
        .await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Sell","trade_date":"2026-06-02",
                   "quantity":1,"price":"100","currency":"USD"}),
        )
        .await;

        let (status, holdings) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        let holding = &holdings["holdings"].as_array().expect("array")[0];
        assert_eq!(holding["quantity"], 2);
        assert_eq!(holding["cost_basis_native"], "200.00");
        assert_eq!(holding["average_cost_native"], "100.00");
        assert_eq!(holding["base"]["cost_basis_base"], "2000.00");
        assert_eq!(holding["base"]["average_cost_base"], "1000.00");
    }

    #[tokio::test]
    async fn holdings_follow_instrument_exchange_symbol_order() {
        let state = AppState::for_tests().await;
        let zzz = instrument(&state, "ZZZ", "NYSE", "USD").await;
        let aaa = instrument(&state, "AAA", "NASDAQ", "USD").await;
        for id in [zzz, aaa] {
            send(
                &state,
                "POST",
                "/api/transactions",
                json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                       "quantity":1,"price":"10","currency":"USD","fx_rate_to_base":"10"}),
            )
            .await;
        }

        let (status, holdings) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        let holdings = holdings["holdings"].as_array().expect("array");
        assert_eq!(holdings.len(), 2);
        assert_eq!(holdings[0]["instrument"]["exchange"], "NASDAQ");
        assert_eq!(holdings[0]["instrument"]["symbol"], "AAA");
        assert_eq!(holdings[1]["instrument"]["exchange"], "NYSE");
        assert_eq!(holdings[1]["instrument"]["symbol"], "ZZZ");
    }

    #[tokio::test]
    async fn hidden_priced_watchlist_members_shift_open_targets_without_changing_the_envelope() {
        let state = AppState::for_tests().await;
        seed_valued(&state, "OPEN", 100, "2500", "High").await;
        let watchlist_id = seed_valued(&state, "WATCH", 100, "500", "Low").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":watchlist_id,"type":"Sell","trade_date":"2026-06-02",
                   "quantity":100,"price":"500","currency":"SEK","fx_rate_to_base":"1"}),
        )
        .await;

        let (status, holdings) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        let holdings = holdings["holdings"].as_array().expect("array");
        assert_eq!(holdings.len(), 1);
        let holding = &holdings[0];
        assert_eq!(holding["row_kind"], "open");
        assert_eq!(holding["instrument"]["symbol"], "OPEN");
        assert_eq!(holding["conviction_target"]["status"], "above");
        assert_eq!(
            holding["conviction_target"]["target_value_base"]["value"],
            "200000.00"
        );
        assert_eq!(
            holding["conviction_target"]["target_gap_base"]["value"],
            "50000.00"
        );
    }

    #[tokio::test]
    async fn include_watchlist_serializes_blank_costs_for_zero_quantity_rows_without_500() {
        let state = AppState::for_tests().await;
        seed_valued(&state, "OPEN", 100, "2500", "High").await;
        let watchlist_id = seed_valued(&state, "WATCH", 100, "500", "Low").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":watchlist_id,"type":"Sell","trade_date":"2026-06-02",
                   "quantity":100,"price":"500","currency":"SEK","fx_rate_to_base":"1"}),
        )
        .await;

        let (status, holdings) = send(
            &state,
            "GET",
            "/api/holdings?include_watchlist=true",
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let holdings = holdings["holdings"].as_array().expect("array");
        assert_eq!(holdings.len(), 2);
        let watchlist = holdings
            .iter()
            .find(|holding| holding["instrument"]["symbol"] == "WATCH")
            .expect("watchlist row");
        assert_eq!(watchlist["row_kind"], "watchlist");
        assert!(watchlist["cost_basis_native"].is_null());
        assert!(watchlist["average_cost_native"].is_null());
        assert!(watchlist["base"].is_null());
        assert_eq!(
            watchlist["valuation"]["market_value_base"]["status"],
            "available"
        );
        assert_eq!(watchlist["valuation"]["market_value_base"]["value"], "0.00");
    }

    #[tokio::test]
    async fn zero_quantity_other_and_unpriced_rows_render_but_stay_out_of_the_pool() {
        let state = AppState::for_tests().await;
        let other_id = instrument(&state, "OTHER", "STO", "SEK").await;
        set_conviction(&state, other_id, "Other").await;

        let unpriced_id = instrument(&state, "UNPRICED", "STO", "SEK").await;
        set_conviction(&state, unpriced_id, "High").await;

        let (status, holdings) = send(
            &state,
            "GET",
            "/api/holdings?include_watchlist=true",
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let holdings = holdings["holdings"].as_array().expect("array");
        assert_eq!(holdings.len(), 2);

        let other = holdings
            .iter()
            .find(|holding| holding["instrument"]["symbol"] == "OTHER")
            .expect("other row");
        assert_eq!(other["row_kind"], "watchlist");
        assert_eq!(other["conviction_target"]["status"], "no_target");
        assert_eq!(
            other["conviction_target"]["target_value_base"]["status"],
            "unavailable"
        );
        assert_eq!(
            other["conviction_target"]["target_value_base"]["reasons"][0],
            "no_target"
        );

        let unpriced = holdings
            .iter()
            .find(|holding| holding["instrument"]["symbol"] == "UNPRICED")
            .expect("unpriced row");
        assert_eq!(unpriced["row_kind"], "watchlist");
        assert_eq!(
            unpriced["conviction_target"]["status"],
            "excluded_unavailable"
        );
        assert_eq!(
            unpriced["conviction_target"]["target_value_base"]["status"],
            "unavailable"
        );
        assert_eq!(
            unpriced["conviction_target"]["target_value_base"]["reasons"][0],
            "price_mapping_disabled"
        );
    }

    #[tokio::test]
    async fn conviction_targets_match_design_example() {
        let state = AppState::for_tests().await;
        seed_valued(&state, "AAA", 1000, "100", "Low").await;
        seed_valued(&state, "BBB", 1000, "300", "Medium").await;
        seed_valued(&state, "CCC", 1000, "300", "High").await;
        seed_valued(&state, "DDD", 1000, "500", "Other").await;

        let holdings = holdings_by_symbol(&state).await;

        let a = &holdings["AAA"]["conviction_target"];
        assert_eq!(a["conviction"], "Low");
        assert_eq!(a["status"], "on_target");
        assert_eq!(a["target_value_base"]["value"], "100000.00");
        assert_eq!(a["target_gap_base"]["value"], "0.00");

        let b = &holdings["BBB"]["conviction_target"];
        assert_eq!(b["status"], "above");
        assert_eq!(b["target_value_base"]["value"], "200000.00");
        assert_eq!(b["target_gap_base"]["value"], "100000.00");

        let c = &holdings["CCC"]["conviction_target"];
        assert_eq!(c["status"], "below");
        assert_eq!(c["target_value_base"]["value"], "400000.00");
        assert_eq!(c["target_gap_base"]["value"], "-100000.00");

        let d = &holdings["DDD"]["conviction_target"];
        assert_eq!(d["conviction"], "Other");
        assert_eq!(d["status"], "no_target");
        assert_eq!(d["target_value_base"]["status"], "unavailable");
        assert_eq!(d["target_value_base"]["reasons"][0], "no_target");
    }

    #[tokio::test]
    async fn editing_one_conviction_reprices_every_eligible_target() {
        let state = AppState::for_tests().await;
        let a = seed_valued(&state, "AAA", 1000, "100", "Low").await;
        let b = seed_valued(&state, "BBB", 1000, "100", "Low").await;

        // Two equal Low holdings each target the pool average of 100000.
        let before = holdings_by_symbol(&state).await;
        assert_eq!(
            before["AAA"]["conviction_target"]["target_value_base"]["value"],
            "100000.00"
        );
        assert_eq!(
            before["BBB"]["conviction_target"]["target_value_base"]["value"],
            "100000.00"
        );

        // Raising B to High moves A's target too (pool 200000, weights 1 and 4).
        set_conviction(&state, b, "High").await;
        let after = holdings_by_symbol(&state).await;
        assert_eq!(
            after["AAA"]["conviction_target"]["target_value_base"]["value"],
            "40000.00"
        );
        assert_eq!(after["AAA"]["conviction_target"]["status"], "above");
        assert_eq!(
            after["BBB"]["conviction_target"]["target_value_base"]["value"],
            "160000.00"
        );
        assert_eq!(after["BBB"]["conviction_target"]["status"], "below");
        let _ = a;
    }

    #[tokio::test]
    async fn convicted_holding_without_price_mapping_is_excluded_unavailable() {
        let state = AppState::for_tests().await;
        // No provider symbol/price mapping: valuation is absent (disabled).
        let id = instrument(&state, "NOPX", "STO", "SEK").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                   "quantity":10,"price":"100","currency":"SEK","fx_rate_to_base":"1"}),
        )
        .await;
        set_conviction(&state, id, "High").await;

        let holdings = holdings_by_symbol(&state).await;
        let target = &holdings["NOPX"]["conviction_target"];
        assert_eq!(target["conviction"], "High");
        assert_eq!(target["status"], "excluded_unavailable");
        assert_eq!(target["target_value_base"]["status"], "unavailable");
        assert_eq!(
            target["target_value_base"]["reasons"][0],
            "price_mapping_disabled"
        );
    }

    #[tokio::test]
    async fn convicted_holding_with_missing_price_is_excluded_unavailable() {
        let state = AppState::for_tests().await;
        use crate::db::provider_symbols;
        // Enabled price mapping but no price row → valuation unavailable.
        let id = instrument(&state, "MISS", "STO", "SEK").await;
        let now = crate::import::now_iso8601();
        provider_symbols::upsert(
            &state.pool,
            &provider_symbols::NewProviderSymbol {
                instrument_id: id,
                provider: crate::providers::PRICE_PROVIDER_PRECEDENCE[0],
                provider_symbol: "MISS".to_owned(),
                asset_class: None,
                currency: Some("SEK".to_owned()),
                enabled: true,
                created_at: now.clone(),
                updated_at: now,
            },
        )
        .await
        .expect("provider symbol");
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-01",
                   "quantity":10,"price":"100","currency":"SEK","fx_rate_to_base":"1"}),
        )
        .await;
        set_conviction(&state, id, "Medium").await;

        let holdings = holdings_by_symbol(&state).await;
        let target = &holdings["MISS"]["conviction_target"];
        assert_eq!(target["status"], "excluded_unavailable");
        // Retains the target-specific reason and carries the underlying
        // market-value reason so the tooltip matches the valuation field.
        let reasons: Vec<&str> = target["target_value_base"]["reasons"]
            .as_array()
            .expect("reasons array")
            .iter()
            .map(|reason| reason.as_str().expect("reason string"))
            .collect();
        assert_eq!(reasons[0], "valuation_unavailable");
        assert!(
            reasons.contains(&"missing_price"),
            "expected underlying valuation reason, got {reasons:?}"
        );
        // The same underlying reason appears in the valuation field beside it.
        let valuation_reasons: Vec<&str> = holdings["MISS"]["valuation"]["market_value_base"]
            ["reasons"]
            .as_array()
            .expect("valuation reasons array")
            .iter()
            .map(|reason| reason.as_str().expect("reason string"))
            .collect();
        assert!(valuation_reasons.contains(&"missing_price"));
    }

    #[tokio::test]
    async fn all_other_holdings_report_no_target_without_treating_values_as_zero() {
        let state = AppState::for_tests().await;
        seed_valued(&state, "AAA", 1000, "100", "Other").await;
        seed_valued(&state, "BBB", 1000, "300", "Other").await;

        let holdings = holdings_by_symbol(&state).await;
        for symbol in ["AAA", "BBB"] {
            let target = &holdings[symbol]["conviction_target"];
            assert_eq!(target["status"], "no_target");
            assert_eq!(target["target_value_base"]["status"], "unavailable");
            assert_eq!(target["target_value_base"]["reasons"][0], "no_target");
        }
    }

    #[tokio::test]
    async fn hidden_watchlist_pool_count_is_reported_without_the_toggle_and_zero_with_it() {
        let state = AppState::for_tests().await;
        seed_valued(&state, "OPEN", 100, "2500", "High").await;
        let watchlist_id = seed_valued(&state, "WATCH", 100, "500", "Low").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":watchlist_id,"type":"Sell","trade_date":"2026-06-02",
                   "quantity":100,"price":"500","currency":"SEK","fx_rate_to_base":"1"}),
        )
        .await;

        let (status, hidden) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(hidden["hidden_watchlist_pool_count"], 1);
        assert_eq!(hidden["holdings"].as_array().expect("array").len(), 1);

        let (status, visible) = send(
            &state,
            "GET",
            "/api/holdings?include_watchlist=true",
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(visible["hidden_watchlist_pool_count"], 0);
        assert_eq!(visible["holdings"].as_array().expect("array").len(), 2);
    }

    #[tokio::test]
    async fn split_fetch_dates_use_utc_and_a_bad_previous_scale_only_blocks_day_change() {
        let (state, holding) = split::before_refresh().await;
        // Already June 16 locally, still the split day in UTC.
        holding
            .close(&state, 12, 100, "2026-06-16T00:30:00+02:00")
            .await;
        let holdings = holdings_by_symbol(&state).await;
        assert_eq!(
            holdings["ZZCARRY"]["valuation"]["market_value_base"]["value"],
            "500.00"
        );

        holding.close(&state, 12, 100, "invalid").await;
        holding.close(&state, 16, 51, "invalid").await;
        let holdings = holdings_by_symbol(&state).await;
        let valuation = &holdings["ZZCARRY"]["valuation"];
        assert_eq!(valuation["market_value_base"]["value"], "510.00");
        assert_eq!(
            valuation["day_change_base"],
            json!({"status":"unavailable","reasons":["split_scale_unknown"]})
        );
    }

    #[tokio::test]
    async fn nasdaq_nordic_close_fetched_after_a_split_is_valued_as_adjusted() {
        use crate::providers::MarketDataProvider::NasdaqNordic;

        // The refreshed and original copies of Friday's close must agree.
        // Valuing both as adjusted happens to pass the refreshed case alone.
        for (fetched_at, close) in [(split::AFTER, 50), (split::BEFORE, 100)] {
            let state = split::state().await;
            let holding = split::Holding::buy(&state, "ZZNORDIC", "80", NasdaqNordic).await;
            set_conviction(&state, holding.id, "Medium").await;
            holding.split(&state).await;
            holding.close(&state, 12, close, fetched_at).await;

            let holdings = holdings_by_symbol(&state).await;
            let row = &holdings["ZZNORDIC"];
            assert_eq!(row["quantity"], 10);
            assert_eq!(
                row["valuation"]["market_value_base"],
                json!({"status":"available","value":"500.00"}),
                "fetched {fetched_at}"
            );
            assert_eq!(row["conviction_target"]["status"], "on_target");
        }
    }

    #[tokio::test]
    async fn holdings_value_a_new_split_before_the_next_refresh() {
        let (state, _) = split::before_refresh().await;
        let holdings = holdings_by_symbol(&state).await;
        let row = &holdings["ZZCARRY"];
        assert_eq!(row["quantity"], 10);
        assert_eq!(
            row["valuation"]["market_value_base"],
            json!({"status":"available","value":"500.00"})
        );
    }

    #[tokio::test]
    async fn day_change_across_a_split_uses_one_scale() {
        let (state, holding) = split::before_refresh().await;
        // Five shares at 100 become ten at 50. Only the move to 51 earns money.
        for (close, change) in [(50, "0.00"), (51, "10.00")] {
            holding.close(&state, 16, close, split::AFTER).await;
            let holdings = holdings_by_symbol(&state).await;
            assert_eq!(
                holdings["ZZCARRY"]["valuation"]["day_change_base"],
                json!({"status":"available","value":change})
            );
        }
    }

    /// The reported defect, end to end: an instrument no Yahoo mapping covers,
    /// priced only by Nasdaq Nordic, must be valued rather than showing
    /// "Valuation missing".
    #[tokio::test]
    async fn nasdaq_only_instrument_is_valued_in_holdings() {
        use crate::db::{prices, provider_symbols};
        use crate::providers::MarketDataProvider;

        let state = AppState::for_tests().await;
        let id = instrument(&state, "JE00BJ7HNC92", "AVANZA", "SEK").await;
        send(
            &state,
            "POST",
            "/api/transactions",
            json!({"instrument_id":id,"type":"Buy","trade_date":"2026-06-12",
                   "quantity":10,"price":"123.30","currency":"SEK"}),
        )
        .await;

        let now = crate::import::now_iso8601();
        provider_symbols::upsert(
            &state.pool,
            &provider_symbols::NewProviderSymbol {
                instrument_id: id,
                provider: MarketDataProvider::NasdaqNordic,
                provider_symbol: "TX2997672".to_owned(),
                asset_class: Some("TRACKER_CERTIFICATES".to_owned()),
                currency: Some("SEK".to_owned()),
                enabled: true,
                created_at: now.clone(),
                updated_at: now.clone(),
            },
        )
        .await
        .expect("nasdaq mapping should insert");
        prices::upsert(
            &state.pool,
            &prices::NewPrice {
                instrument_id: id,
                provider: MarketDataProvider::NasdaqNordic,
                provider_symbol: "TX2997672".to_owned(),
                date: crate::clock::Clock::System.today(),
                close: "124.10".parse().expect("close"),
                currency: "SEK".to_owned(),
                fetched_at: now,
            },
        )
        .await
        .expect("nasdaq price should insert");

        let (status, holdings) = send(&state, "GET", "/api/holdings", Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        let holding = &holdings["holdings"].as_array().expect("array")[0];
        let valuation = &holding["valuation"];
        assert!(
            !valuation.is_null(),
            "a Nasdaq-priced holding must carry a valuation"
        );
        assert_eq!(valuation["market_value_base"]["status"], "available");
        assert_eq!(valuation["market_value_base"]["value"], "1241.00");
    }
}
