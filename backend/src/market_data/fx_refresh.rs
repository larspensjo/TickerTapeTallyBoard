use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use sqlx::sqlite::SqlitePool;

use crate::{
    db::{
        fundamental_values, fundamentals_sources, fx_rates, market_data_runs, quarter_rate_attempts,
    },
    domain::{
        company_figures::{book_check_quarter, too_old_for_quarter_end},
        currency::subunit_of,
    },
    import::now_iso8601,
    providers::BASE_FX_PROVIDER,
};

use super::{
    effective_prices,
    fundamentals_refresh::{FundamentalsItem, FundamentalsItemStatus},
    price_source_refresh::provider_error_status,
    provider_registry::ProviderSet,
    refresh::{RefreshLease, RefreshTarget, RefreshWindow},
    refresh_contract::{MarketDataError, RefreshItem, RefreshItemKind, RefreshItemStatus},
    refresh_progress::StepPart,
};
use crate::db::instruments::InstrumentRow;

const SEK: &str = "SEK";
const QUARTER_END_RATE_DAYS: i64 = 10;

pub(super) struct FxRefreshOutcome {
    pub(super) attempted_currencies: BTreeSet<String>,
    pub(super) fx_rates_written: usize,
    pub(super) failed_items: usize,
    pub(super) items: Vec<RefreshItem>,
}

pub(super) async fn refresh_fx_rates(
    providers: &ProviderSet,
    pool: &SqlitePool,
    currencies: BTreeSet<String>,
    window: &RefreshWindow,
    lease: &RefreshLease,
) -> Result<FxRefreshOutcome, MarketDataError> {
    let mut fx_rates_written = 0usize;
    let mut failed_items = 0usize;
    let mut items = Vec::new();
    let mut attempted_currencies = BTreeSet::new();

    for currency in currencies {
        let should_request = requests_rate(&currency);
        if subunit_of(&currency).is_some() {
            failed_items += 1;
            crate::engine_warn!(
                "market data refresh skipped fx currency={} run_id={} reason=fx_subunit_currency",
                currency,
                lease.run_id
            );
            items.push(RefreshItem {
                kind: RefreshItemKind::Fx,
                instrument_id: None,
                provider: Some(BASE_FX_PROVIDER.to_string()),
                symbol_or_pair: format!("{currency}/{SEK}"),
                status: RefreshItemStatus::Unavailable,
                reason: Some("fx_subunit_currency".to_owned()),
                rows_written: 0,
            });
            continue;
        }
        attempted_currencies.insert(currency.clone());
        if !should_request {
            continue;
        }

        match providers
            .fx_provider()
            .fx_history(&currency, SEK, window.start, window.end)
            .await
        {
            Ok(rows) => {
                let rows_to_write = rows.clone();
                let write = crate::db::market_data_runs::fenced_write(
                    pool,
                    lease.run_id,
                    &lease.owner,
                    |conn| {
                        Box::pin(async move {
                            for row in &rows_to_write {
                                fx_rates::upsert(
                                    &mut *conn,
                                    &fx_rates::NewFxRate {
                                        base: row.base.clone(),
                                        quote: row.quote.clone(),
                                        date: row.date,
                                        rate: row.rate,
                                        provider: BASE_FX_PROVIDER,
                                        fetched_at: now_iso8601(),
                                    },
                                )
                                .await?;
                            }
                            Ok(())
                        })
                    },
                )
                .await?;
                if write.is_err() {
                    return Err(MarketDataError::LeaseLost);
                }
                fx_rates_written += rows.len();
                items.push(RefreshItem {
                    kind: RefreshItemKind::Fx,
                    instrument_id: None,
                    provider: Some(BASE_FX_PROVIDER.to_string()),
                    symbol_or_pair: format!("{currency}/{SEK}"),
                    status: RefreshItemStatus::Fetched,
                    reason: None,
                    rows_written: rows.len(),
                });
            }
            Err(error) => {
                failed_items += 1;
                crate::engine_warn!(
                    "market data refresh fx failure pair={}/{} reason={} message={}",
                    currency,
                    SEK,
                    error.reason_code(),
                    error.message()
                );
                items.push(RefreshItem {
                    kind: RefreshItemKind::Fx,
                    instrument_id: None,
                    provider: Some(BASE_FX_PROVIDER.to_string()),
                    symbol_or_pair: format!("{currency}/{SEK}"),
                    status: provider_error_status(&error),
                    reason: Some(error.reason_code().to_owned()),
                    rows_written: 0,
                });
            }
        }
        lease.progress.advance();
    }

    Ok(FxRefreshOutcome {
        attempted_currencies,
        fx_rates_written,
        failed_items,
        items,
    })
}

pub(super) fn target_currencies(targets: &[RefreshTarget]) -> BTreeSet<String> {
    targets
        .iter()
        .map(|target| {
            let currency = target.currency.trim();
            if subunit_of(currency).is_some() {
                currency.to_owned()
            } else {
                currency.to_ascii_uppercase()
            }
        })
        .filter(|currency| !currency.is_empty())
        .collect()
}

pub(super) fn requested_currency_count(currencies: &BTreeSet<String>) -> usize {
    currencies
        .iter()
        .filter(|currency| requests_rate(currency))
        .count()
}

fn requests_rate(currency: &str) -> bool {
    subunit_of(currency).is_none() && !currency.eq_ignore_ascii_case(SEK)
}

/// Verified ECB reference currencies. Unsupported report currencies remain an
/// explicit FX gap and are never sent to the provider.
pub use crate::domain::fundamentals::ECB_CURRENCIES;

pub(super) async fn complete_report_fx(
    providers: &ProviderSet,
    pool: &SqlitePool,
    targets: &[RefreshTarget],
    window: &RefreshWindow,
    lease: &RefreshLease,
    attempted: &mut BTreeSet<String>,
) -> Result<Vec<FundamentalsItem>, MarketDataError> {
    let needed = async {
        let mut needed = BTreeMap::<String, Vec<(i64, fundamentals_sources::LinkToken)>>::new();
        for target in targets {
            let id = target.instrument.id;
            if let Some(link) = fundamentals_sources::find(pool, id).await? {
                for currency in fundamental_values::report_currencies(pool, id).await? {
                    if currency != SEK
                        && ECB_CURRENCIES.contains(&currency.as_str())
                        && !attempted.contains(&currency)
                    {
                        needed
                            .entry(currency)
                            .or_default()
                            .push((id, link.token.clone()));
                    }
                }
            }
        }
        Ok::<_, MarketDataError>(needed)
    }
    .await;
    let part = lease.progress.begin_part(
        StepPart::ReportCurrencyRates,
        needed.as_ref().ok().map(BTreeMap::len),
    );
    let result = match needed {
        Ok(needed) => fetch_report_fx(providers, pool, window, lease, attempted, needed).await,
        Err(error) => Err(error),
    };
    part.finish_result(&result);
    result
}

async fn fetch_report_fx(
    providers: &ProviderSet,
    pool: &SqlitePool,
    window: &RefreshWindow,
    lease: &RefreshLease,
    attempted: &mut BTreeSet<String>,
    needed: BTreeMap<String, Vec<(i64, fundamentals_sources::LinkToken)>>,
) -> Result<Vec<FundamentalsItem>, MarketDataError> {
    let mut items = Vec::new();
    for (currency, links) in needed {
        if lease.cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Err(MarketDataError::LeaseLost);
        }
        attempted.insert(currency.clone());
        items.extend(fetch_figures_rates(providers, pool, window, lease, currency, links).await?);
        lease.progress.advance();
    }
    Ok(items)
}

/// The price-to-book check compares a quarter-end close with reported equity. The
/// ordinary refresh window is too short to reach back to a new instrument's or a new
/// currency's last quarter end, so those few days are requested here, once a day.
pub(super) async fn complete_quarter_end_rates(
    providers: &ProviderSet,
    pool: &SqlitePool,
    targets: &[RefreshTarget],
    clock: &crate::clock::Clock,
    lease: &RefreshLease,
) -> Result<Vec<FundamentalsItem>, MarketDataError> {
    let today = clock.today();
    let mut needed =
        BTreeMap::<(String, NaiveDate), Vec<(i64, fundamentals_sources::LinkToken)>>::new();
    for target in targets {
        let id = target.instrument.id;
        let Some(link) = fundamentals_sources::find(pool, id).await? else {
            continue;
        };
        for (currency, end) in missing_quarter_end_rates(pool, &target.instrument, today).await? {
            needed
                .entry((currency, end))
                .or_default()
                .push((id, link.token.clone()));
        }
    }
    if needed.is_empty() {
        return Ok(vec![]);
    }
    let part = lease
        .progress
        .begin_part(StepPart::ReportCurrencyRates, Some(needed.len()));
    let result = async {
        let mut items = Vec::new();
        for ((currency, end), links) in needed {
            if lease.cancelled.load(std::sync::atomic::Ordering::Acquire) {
                return Err(MarketDataError::LeaseLost);
            }
            let reserved = currency.clone();
            let first_today =
                market_data_runs::fenced_write(pool, lease.run_id, &lease.owner, |conn| {
                    Box::pin(async move {
                        quarter_rate_attempts::begin(conn, &reserved, end, today).await
                    })
                })
                .await?
                .map_err(|_| MarketDataError::LeaseLost)?;
            if first_today {
                let window = RefreshWindow {
                    start: end - chrono::Duration::days(QUARTER_END_RATE_DAYS - 1),
                    end,
                };
                items.extend(
                    fetch_figures_rates(providers, pool, &window, lease, currency, links).await?,
                );
            }
            lease.progress.advance();
        }
        Ok(items)
    }
    .await;
    part.finish_result(&result);
    result
}

/// Currencies without a usable rate at the close the price-to-book check would use.
async fn missing_quarter_end_rates(
    pool: &SqlitePool,
    instrument: &InstrumentRow,
    today: NaiveDate,
) -> Result<Vec<(String, NaiveDate)>, MarketDataError> {
    let instrument_id = instrument.id;
    let values = fundamental_values::active_values(pool, instrument_id).await?;
    let Some(end) = book_check_quarter(values.iter().map(|v| &v.input), today) else {
        return Ok(vec![]);
    };
    let sources = effective_prices::enabled_price_sources(pool, instrument_id).await?;
    // Older prices of a new instrument arrive after this step. Its own currency and
    // the quarter end already tell which rates their close will need.
    let (close_currency, close_date) =
        match effective_prices::effective_quarter_end_close(pool, instrument_id, end, &sources)
            .await?
        {
            Some(close) if !too_old_for_quarter_end(end, close.candidate.date) => {
                (close.candidate.currency, close.candidate.date)
            }
            _ => (instrument.currency.clone(), end),
        };
    let currencies: BTreeSet<_> = fundamental_values::report_currencies(pool, instrument_id)
        .await?
        .into_iter()
        .filter(|currency| *currency != close_currency)
        .collect();
    if currencies.is_empty() {
        return Ok(vec![]);
    }
    let mut missing = Vec::new();
    for currency in currencies.into_iter().chain([close_currency]) {
        if currency == SEK || !ECB_CURRENCIES.contains(&currency.as_str()) {
            continue;
        }
        let rate =
            fx_rates::find_latest_on_or_before(pool, &currency, SEK, BASE_FX_PROVIDER, close_date)
                .await?
                .map(|row| row.date_value())
                .transpose()?;
        if rate.is_none_or(|date| too_old_for_quarter_end(end, date)) {
            missing.push((currency, end));
        }
    }
    Ok(missing)
}

async fn fetch_figures_rates(
    providers: &ProviderSet,
    pool: &SqlitePool,
    window: &RefreshWindow,
    lease: &RefreshLease,
    currency: String,
    links: Vec<(i64, fundamentals_sources::LinkToken)>,
) -> Result<Vec<FundamentalsItem>, MarketDataError> {
    let mut items = Vec::new();
    let response = providers
        .fx_provider()
        .fx_history(&currency, SEK, window.start, window.end)
        .await;
    let rows = response.and_then(|rows| {
        if rows.is_empty()
            || rows.iter().any(|r| {
                r.base != currency || r.quote != SEK || r.rate <= rust_decimal::Decimal::ZERO
            })
        {
            Err(crate::providers::ProviderError::new(
                BASE_FX_PROVIDER.to_string(),
                crate::providers::ProviderMissingReason::NoDataInRange,
                "no valid report-currency rates",
            ))
        } else {
            Ok(rows)
        }
    });
    let mut status = FundamentalsItemStatus::Fetched;
    let mut reason = None;
    match rows {
        Ok(rows) => {
            let guards = links.clone();
            let written =
                market_data_runs::fenced_write(pool, lease.run_id, &lease.owner, |conn| {
                    Box::pin(async move {
                        for (id, token) in guards {
                            if !fundamentals_sources::matches(conn, id, Some(&token)).await? {
                                return Ok(false);
                            }
                        }
                        for row in rows {
                            fx_rates::upsert(
                                &mut *conn,
                                &fx_rates::NewFxRate {
                                    base: row.base,
                                    quote: row.quote,
                                    date: row.date,
                                    rate: row.rate,
                                    provider: BASE_FX_PROVIDER,
                                    fetched_at: now_iso8601(),
                                },
                            )
                            .await?;
                        }
                        Ok(true)
                    })
                })
                .await?;
            match written {
                Err(_) => return Err(MarketDataError::LeaseLost),
                Ok(false) => {
                    status = FundamentalsItemStatus::Superseded;
                    reason = Some("superseded".to_owned());
                }
                Ok(true) => {}
            }
        }
        Err(error) => {
            status = FundamentalsItemStatus::Failed;
            reason = Some(error.reason_code().to_owned());
            for (id, token) in &links {
                crate::engine_warn!("fundamentals FX completion failure instrument_id={} symbol={:?} endpoint=https://api.frankfurter.dev/v2/rates pair={}/SEK run_id={} link_generation={} reason={} message={}", id, token.symbol, currency, lease.run_id, token.generation, error.reason_code(), error.message());
            }
        }
    }
    for (id, token) in links {
        items.push(FundamentalsItem {
            instrument_id: id,
            symbol: token.symbol,
            status,
            reason: reason.clone(),
            fx_pair: Some(format!("{currency}/SEK")),
            missing_inputs: vec![],
        });
    }
    Ok(items)
}
