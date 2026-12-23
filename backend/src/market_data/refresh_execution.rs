use std::{collections::BTreeMap, sync::atomic::Ordering};

use sqlx::sqlite::SqlitePool;

use crate::{
    db::{instruments, transactions},
    domain,
    market_data::effective_prices,
    providers::MarketDataProvider,
};

use super::{
    backup_price_source::{self, PricePass},
    fx_refresh,
    provider_registry::{self, ProviderSet},
    refresh::{self, RefreshLease},
    refresh_contract::{
        MarketDataError, RefreshItem, RefreshItemKind, RefreshItemStatus, RefreshMode,
        RefreshPricesRequest, RefreshRunStatus,
    },
    refresh_progress::{RefreshStep, StepOutcome},
    symbol_seeding,
};

pub(super) struct RefreshOutcome {
    pub(super) fundamentals: super::fundamentals_refresh::FundamentalsSummary,
    pub(super) status: RefreshRunStatus,
    pub(super) message: Option<String>,
    pub(super) prices_written: usize,
    pub(super) fx_rates_written: usize,
    pub(super) unmapped_instruments: usize,
    pub(super) failed_items: usize,
    pub(super) items: Vec<RefreshItem>,
}

impl RefreshOutcome {
    fn lease_lost(
        prices_written: usize,
        fx_rates_written: usize,
        unmapped_instruments: usize,
        failed_items: usize,
        items: Vec<RefreshItem>,
    ) -> Self {
        Self {
            fundamentals: Default::default(),
            status: RefreshRunStatus::Failed,
            message: Some("lease_lost".to_owned()),
            prices_written,
            fx_rates_written,
            unmapped_instruments,
            failed_items,
            items,
        }
    }
}

pub(super) struct RefreshTarget {
    pub(super) instrument: crate::db::instruments::InstrumentRow,
    pub(super) currency: String,
}

pub(super) async fn execute_refresh(
    providers: &ProviderSet,
    pool: &SqlitePool,
    clock: &crate::clock::Clock,
    request: &RefreshPricesRequest,
    lease: &RefreshLease,
) -> Result<RefreshOutcome, MarketDataError> {
    let today = clock.today();
    let inputs = async {
        let target_window = refresh::refresh_window(request, pool, today).await?;
        let transactions = transactions::all_for_holdings(pool).await?;
        let grouped = group_transactions(transactions);
        let instruments = instruments::list(pool).await?;
        Ok::<_, MarketDataError>((target_window, grouped, instruments))
    }
    .await;
    if inputs.is_err() {
        lease
            .progress
            .begin_step(RefreshStep::SymbolMatching, None)
            .finish_result(&inputs);
    }
    let (target_window, grouped, instruments) = inputs?;
    let search_providers = providers.symbol_search_providers();
    let predicted_searches =
        symbol_seeding::predict_searches(pool, &instruments, search_providers, lease).await;
    let mut matching_step = lease
        .progress
        .begin_step(RefreshStep::SymbolMatching, Some(predicted_searches.len()));
    let mut prices_written = 0usize;
    let mut fx_rates_written = 0usize;
    let mut unmapped_instruments = 0usize;
    let mut failed_items = 0usize;
    let mut items = Vec::new();
    let ambiguous = match symbol_seeding::seed_provider_symbols(
        pool,
        &instruments,
        search_providers,
        lease,
        &predicted_searches,
    )
    .await
    {
        Ok(ambiguous) => ambiguous,
        Err(MarketDataError::LeaseLost) => {
            matching_step.fail(StepOutcome::LeaseLost);
            return Ok(RefreshOutcome::lease_lost(0, 0, 0, 0, Vec::new()));
        }
        Err(error) => {
            matching_step.fail(StepOutcome::Error);
            return Err(error);
        }
    };
    matching_step.finish();

    let targets = select_targets(instruments, &grouped, request.mode);
    if targets.is_err() {
        lease
            .progress
            .begin_step(RefreshStep::Prices, None)
            .finish_result(&targets);
    }
    let targets = targets?;
    match backup_price_source::connect(providers, pool, &targets, lease).await {
        Err(MarketDataError::LeaseLost) => {
            return Ok(RefreshOutcome::lease_lost(0, 0, 0, 0, Vec::new()));
        }
        connected => connected?,
    }
    let mut predicted_sources = Vec::with_capacity(targets.len());
    for target in &targets {
        let sources = match effective_prices::enabled_price_sources(pool, target.instrument.id)
            .await
        {
            Ok(sources) => sources
                .into_iter()
                .map(|source| source.provider)
                .collect::<Vec<_>>(),
            Err(_) => {
                crate::engine_warn!(
                    "market data refresh prediction failed run_id={} step=prices operation=read_mappings instrument_id={}",
                    lease.run_id,
                    target.instrument.id
                );
                Vec::new()
            }
        };
        predicted_sources.push(sources);
    }
    let total = predicted_sources.iter().map(Vec::len).sum();
    let mut prices_step = lease.progress.begin_step(RefreshStep::Prices, Some(total));
    let mut rows_by_provider: Vec<(MarketDataProvider, usize)> = Vec::new();
    let mut price_pass = PricePass::default();

    for (target, mut predicted) in targets.iter().zip(predicted_sources) {
        if lease.cancelled.load(Ordering::Acquire) {
            prices_step.fail(StepOutcome::LeaseLost);
            return Ok(RefreshOutcome::lease_lost(
                prices_written,
                fx_rates_written,
                unmapped_instruments,
                failed_items,
                items,
            ));
        }
        let sources = effective_prices::enabled_price_sources(pool, target.instrument.id)
            .await
            .inspect_err(|_| prices_step.fail(StepOutcome::Error))?;

        if sources.is_empty() {
            unmapped_instruments += 1;
            items.push(unsourced_item(target, &ambiguous));
        }

        let mut supplied = Vec::new();
        for source in &sources {
            if lease.cancelled.load(Ordering::Acquire) {
                prices_step.fail(StepOutcome::LeaseLost);
                return Ok(RefreshOutcome::lease_lost(
                    prices_written,
                    fx_rates_written,
                    unmapped_instruments,
                    failed_items,
                    items,
                ));
            }
            let outcome = match price_pass
                .refresh_source(
                    providers,
                    pool,
                    target,
                    source,
                    &supplied,
                    &target_window,
                    request.mode,
                    lease,
                )
                .await
            {
                Ok(Some(outcome)) => outcome,
                // A backup that was not needed; its count advances below.
                Ok(None) => continue,
                Err(MarketDataError::LeaseLost) => {
                    prices_step.fail(StepOutcome::LeaseLost);
                    return Ok(RefreshOutcome::lease_lost(
                        prices_written,
                        fx_rates_written,
                        unmapped_instruments,
                        failed_items,
                        items,
                    ));
                }
                Err(error) => {
                    prices_step.fail(StepOutcome::Error);
                    return Err(error);
                }
            };
            if outcome.failed {
                failed_items += 1;
            }
            prices_written += outcome.item.rows_written;
            if outcome.item.rows_written > 0 {
                supplied.push(source.provider);
                provider_registry::add_provider_rows(
                    &mut rows_by_provider,
                    source.provider,
                    outcome.item.rows_written,
                );
            }
            items.push(outcome.item);
            items.extend(outcome.dividend_item);
            if let Some(index) = predicted
                .iter()
                .position(|provider| *provider == source.provider)
            {
                predicted.swap_remove(index);
                lease.progress.advance();
            }
        }
        for _ in predicted {
            lease.progress.advance();
        }
    }

    if lease.cancelled.load(Ordering::Acquire) {
        prices_step.fail(StepOutcome::LeaseLost);
        return Ok(RefreshOutcome::lease_lost(
            prices_written,
            fx_rates_written,
            unmapped_instruments,
            failed_items,
            items,
        ));
    }
    prices_step.finish();
    let currencies = fx_refresh::target_currencies(&targets);
    let mut fx_step = lease.progress.begin_step(
        RefreshStep::ExchangeRates,
        Some(fx_refresh::requested_currency_count(&currencies)),
    );
    let fx_outcome = match fx_refresh::refresh_fx_rates(
        providers,
        pool,
        currencies,
        &target_window,
        lease,
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(MarketDataError::LeaseLost) => {
            fx_step.fail(StepOutcome::LeaseLost);
            return Ok(RefreshOutcome::lease_lost(
                prices_written,
                fx_rates_written,
                unmapped_instruments,
                failed_items,
                items,
            ));
        }
        Err(error) => {
            fx_step.fail(StepOutcome::Error);
            return Err(error);
        }
    };
    fx_step.finish();
    fx_rates_written += fx_outcome.fx_rates_written;
    failed_items += fx_outcome.failed_items;
    items.extend(fx_outcome.items);

    let fundamentals = if request.mode == RefreshMode::Latest {
        let mut figures_step = lease.progress.begin_step(RefreshStep::CompanyFigures, None);
        match super::fundamentals_refresh::run(
            providers,
            pool,
            &targets,
            clock,
            &target_window,
            lease,
            fx_outcome.attempted_currencies,
        )
        .await
        {
            Ok(summary) => {
                figures_step.finish();
                summary
            }
            Err(MarketDataError::LeaseLost) => {
                figures_step.fail(StepOutcome::LeaseLost);
                return Ok(RefreshOutcome::lease_lost(
                    prices_written,
                    fx_rates_written,
                    unmapped_instruments,
                    failed_items,
                    items,
                ));
            }
            Err(error) => {
                figures_step.fail(StepOutcome::Error);
                crate::engine_error!("fundamentals phase failure instrument_id=none symbol=none endpoint=repository run_id={} link_generation=none reason=repository_error message={}", lease.run_id, error);
                super::fundamentals_refresh::FundamentalsSummary {
                    status: crate::domain::fundamentals::FundamentalsStatus::Failed,
                    ..Default::default()
                }
            }
        }
    } else {
        Default::default()
    };

    let mut history_provider_stopped = false;
    if request.mode == RefreshMode::Latest {
        let history_result = super::history_topup::run(
            super::history_topup::HistoryPass {
                providers,
                pool,
                clock,
                lease,
                unanswered: price_pass.unanswered(),
            },
            &targets,
            &grouped,
            &mut items,
        )
        .await;
        match history_result {
            Ok(outcome) => {
                history_provider_stopped =
                    outcome == super::history_topup::PassOutcome::ProviderStopped;
            }
            Err(error) => {
                if matches!(error, MarketDataError::LeaseLost) {
                    return Ok(RefreshOutcome {
                        fundamentals,
                        ..RefreshOutcome::lease_lost(
                            prices_written,
                            fx_rates_written,
                            unmapped_instruments,
                            failed_items,
                            items,
                        )
                    });
                }
                // The history pass logs the failing operation with its instrument context.
                items.push(RefreshItem {
                    kind: RefreshItemKind::History,
                    instrument_id: None,
                    provider: None,
                    symbol_or_pair: String::new(),
                    status: RefreshItemStatus::Failed,
                    reason: Some("repository_error".to_owned()),
                    rows_written: 0,
                });
            }
        }
    }

    if history_provider_stopped {
        lease.progress.skip_step(RefreshStep::MarketIndexes);
    } else if request.mode == RefreshMode::Latest {
        if let Err(error) = super::market_index_refresh::run(
            super::market_index_refresh::IndexRefresh {
                providers,
                pool,
                clock,
                window: &target_window,
                lease,
            },
            &targets,
            &grouped,
            &mut items,
        )
        .await
        {
            if matches!(error, MarketDataError::LeaseLost) {
                return Ok(RefreshOutcome {
                    fundamentals,
                    ..RefreshOutcome::lease_lost(
                        prices_written,
                        fx_rates_written,
                        unmapped_instruments,
                        failed_items,
                        items,
                    )
                });
            }
            crate::engine_warn!("market index refresh failure run_id={} index=unknown provider=YAHOO symbol=unknown start={} end={} reason=repository_error message={}", lease.run_id, target_window.start, target_window.end, error);
            items.push(RefreshItem {
                kind: RefreshItemKind::MarketIndex,
                instrument_id: None,
                provider: Some(MarketDataProvider::Yahoo.to_string()),
                symbol_or_pair: String::new(),
                status: RefreshItemStatus::Failed,
                reason: Some("repository_error".to_owned()),
                rows_written: 0,
            });
        }
    }

    let status = if failed_items == 0 && unmapped_instruments == 0 {
        RefreshRunStatus::Succeeded
    } else if prices_written == 0 && fx_rates_written == 0 {
        RefreshRunStatus::Failed
    } else {
        RefreshRunStatus::Partial
    };

    let by_provider = provider_registry::describe_provider_split(&rows_by_provider);
    crate::engine_info!(
        "market data refresh provider split {by_provider} unmapped={unmapped_instruments} failed={failed_items}"
    );
    let message = Some(format!(
        "prices_written={prices_written} fx_rates_written={fx_rates_written} unmapped={unmapped_instruments} failed={failed_items} by_provider=[{by_provider}]"
    ));

    Ok(RefreshOutcome {
        fundamentals,
        status,
        message,
        prices_written,
        fx_rates_written,
        unmapped_instruments,
        failed_items,
        items,
    })
}

fn select_targets(
    instruments: Vec<instruments::InstrumentRow>,
    grouped: &BTreeMap<i64, Vec<crate::db::transactions::TransactionRow>>,
    mode: RefreshMode,
) -> Result<Vec<RefreshTarget>, MarketDataError> {
    let mut targets = Vec::new();
    for instrument in instruments {
        let has_history = grouped.contains_key(&instrument.id);
        let position = position_for_instrument(grouped, instrument.id)?;
        let should_skip = match mode {
            RefreshMode::Latest => {
                let conviction = match domain::ConvictionLevel::from_db_str(&instrument.conviction)
                {
                    Some(conviction) => conviction,
                    None => {
                        return Err(MarketDataError::internal(format!(
                            "stored unknown conviction {:?} for instrument {}",
                            instrument.conviction, instrument.id
                        )));
                    }
                };
                position.quantity == 0
                    && !matches!(
                        conviction,
                        domain::ConvictionLevel::Low
                            | domain::ConvictionLevel::Medium
                            | domain::ConvictionLevel::High
                    )
            }
            RefreshMode::Backfill => !has_history,
        };
        if should_skip {
            continue;
        }

        let currency = instrument.currency.clone();
        targets.push(RefreshTarget {
            instrument,
            currency,
        });
    }

    Ok(targets)
}

pub(super) fn group_transactions(
    rows: Vec<crate::db::transactions::TransactionRow>,
) -> BTreeMap<i64, Vec<crate::db::transactions::TransactionRow>> {
    let mut grouped: BTreeMap<i64, Vec<crate::db::transactions::TransactionRow>> = BTreeMap::new();
    for row in rows {
        grouped.entry(row.instrument_id).or_default().push(row);
    }
    grouped
}

pub(super) fn position_for_instrument(
    grouped: &BTreeMap<i64, Vec<crate::db::transactions::TransactionRow>>,
    instrument_id: i64,
) -> Result<domain::Position, MarketDataError> {
    let ledger = match grouped.get(&instrument_id) {
        Some(rows) => rows
            .iter()
            .map(|row| row.to_ledger())
            .collect::<Result<Vec<_>, _>>()?,
        None => Vec::new(),
    };
    domain::derive_position(&ledger).map_err(|error| {
        MarketDataError::internal(format!(
            "inconsistent stored ledger for instrument {}: {error:?}",
            instrument_id
        ))
    })
}

/// Report an instrument that ended the run with no usable price source.
///
/// An ambiguity is a distinct state from "no provider carries this": it
/// means a hand mapping would fix it, so it is named rather than folded
/// into `Unmapped`. Both count as unmapped, because action is needed.
fn unsourced_item(target: &RefreshTarget, ambiguous: &BTreeMap<i64, String>) -> RefreshItem {
    match ambiguous.get(&target.instrument.id) {
        Some(candidates) => RefreshItem {
            kind: RefreshItemKind::Price,
            instrument_id: Some(target.instrument.id),
            provider: Some(MarketDataProvider::NasdaqNordic.to_string()),
            symbol_or_pair: target.instrument.symbol.clone(),
            status: RefreshItemStatus::Ambiguous,
            reason: Some(format!("ambiguous_match: {candidates}")),
            rows_written: 0,
        },
        None => RefreshItem {
            kind: RefreshItemKind::Price,
            instrument_id: Some(target.instrument.id),
            provider: None,
            symbol_or_pair: target.instrument.symbol.clone(),
            status: RefreshItemStatus::Unmapped,
            reason: Some("symbol_unmapped".to_owned()),
            rows_written: 0,
        },
    }
}
