//! Backup prices for a listing whose ordinary source has stopped answering.
//!
//! The backup is asked only in a refresh in which the primary source supplied
//! nothing or is behind, and only adds days without a stored primary close. The primary wins
//! every day it has, so it takes over again as soon as it answers.
use chrono::{Duration, NaiveDate};
use rust_decimal::Decimal;
use sqlx::SqlitePool;

use crate::{
    db::{instruments::InstrumentRow, market_data_runs, prices, provider_symbols},
    domain::{closes_agree, trading_days_stale},
    import::now_iso8601,
    providers::{
        DailyClose, MarketDataProvider, PriceHistoryRequest, ProviderError, ProviderMissingReason,
    },
};

use super::{
    effective_prices::PriceSourceMapping,
    price_source_refresh::{self, SourceRefreshOutcome},
    provider_registry::ProviderSet,
    refresh::{RefreshLease, RefreshTarget, RefreshWindow},
    refresh_contract::{
        MarketDataError, RefreshItem, RefreshItemKind, RefreshItemStatus, RefreshMode,
    },
};

/// The backup quotes the market maker's last price, not the exchange's close;
/// over a year the two stayed within 2%. More means another product or scale.
const MAX_DEVIATION_PERCENT: Decimal = Decimal::from_parts(5, 0, 0, false, 0);
/// A larger move from one day to the next is taken for a changed scale. The
/// certificate's largest in a year was 13%; a split is refused as well.
const MAX_DAILY_MOVE_PERCENT: Decimal = Decimal::from_parts(30, 0, 0, false, 0);
/// An answering primary usually lacks today's close, which is not an outage.
const PRIMARY_MAX_AGE_TRADING_DAYS: i64 = 1;
/// Holidays and gaps can hide the latest primary close from the backup's days.
const COMPARISON_DAYS: i64 = 14;

struct BackupListing {
    isin: &'static str,
    currency: &'static str,
    provider: MarketDataProvider,
    primary: MarketDataProvider,
}

const BACKUP_LISTINGS: &[BackupListing] = &[BackupListing {
    isin: "JE00BJ7HNC92",
    currency: "SEK",
    provider: MarketDataProvider::MorganStanley,
    primary: MarketDataProvider::NasdaqNordic,
}];

fn listing_for(instrument: &InstrumentRow) -> Option<&'static BackupListing> {
    BACKUP_LISTINGS.iter().find(|listing| {
        instrument
            .isin
            .as_deref()
            .unwrap_or(&instrument.symbol)
            .trim()
            .eq_ignore_ascii_case(listing.isin)
            && instrument.currency.eq_ignore_ascii_case(listing.currency)
    })
}

/// Whether this mapping names the one listing the backup was verified for.
pub(crate) fn is_supported_mapping(
    instrument: &InstrumentRow,
    provider: MarketDataProvider,
    provider_symbol: &str,
    currency: Option<&str>,
) -> bool {
    listing_for(instrument).is_some_and(|listing| {
        listing.provider == provider
            && listing.isin == provider_symbol
            && currency.is_none_or(|currency| currency == listing.currency)
    })
}

/// Connect the backup beside an enabled primary. An existing mapping, also a
/// disabled one, is left as it is.
pub(super) async fn connect(
    providers: &ProviderSet,
    pool: &SqlitePool,
    targets: &[RefreshTarget],
    lease: &RefreshLease,
) -> Result<(), MarketDataError> {
    for target in targets {
        let instrument = &target.instrument;
        let Some(listing) = listing_for(instrument) else {
            continue;
        };
        if providers.price_provider(listing.provider).is_none()
            || provider_symbols::find_by_instrument_provider(pool, instrument.id, listing.provider)
                .await?
                .is_some()
        {
            continue;
        }
        let now = now_iso8601();
        let mapping = provider_symbols::NewProviderSymbol {
            instrument_id: instrument.id,
            provider: listing.provider,
            provider_symbol: listing.isin.to_owned(),
            asset_class: None,
            currency: Some(listing.currency.to_owned()),
            enabled: true,
            created_at: now.clone(),
            updated_at: now,
        };
        let connected = market_data_runs::fenced_write(pool, lease.run_id, &lease.owner, |conn| {
            Box::pin(async move {
                provider_symbols::connect_beside(conn, &mapping, listing.primary).await
            })
        })
        .await?
        .map_err(|_| MarketDataError::LeaseLost)?;
        if connected {
            crate::engine_info!(
                "market data connected backup source instrument_id={} provider={} isin={} run_id={}",
                instrument.id,
                listing.provider,
                listing.isin,
                lease.run_id
            );
        }
    }
    Ok(())
}

/// What a price pass has learned about its sources so far.
#[derive(Default)]
pub(super) struct PricePass {
    /// The first Nasdaq price request without an answer ends its turn: every
    /// further one would wait for the full timeout.
    nasdaq_unanswered: bool,
}

impl PricePass {
    /// The source later passes of this refresh must not ask again.
    pub(super) fn unanswered(&self) -> Option<MarketDataProvider> {
        self.nasdaq_unanswered
            .then_some(MarketDataProvider::NasdaqNordic)
    }

    /// Refresh one source of an instrument, called in precedence order. `None`
    /// means a backup that was not needed; `supplied` names the sources that
    /// already returned prices for this instrument.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn refresh_source(
        &mut self,
        providers: &ProviderSet,
        pool: &SqlitePool,
        target: &RefreshTarget,
        source: &PriceSourceMapping,
        supplied: &[MarketDataProvider],
        window: &RefreshWindow,
        mode: RefreshMode,
        lease: &RefreshLease,
    ) -> Result<Option<SourceRefreshOutcome>, MarketDataError> {
        if source.provider.is_backup() {
            return refresh_backup(
                providers, pool, target, source, supplied, window, mode, lease,
            )
            .await;
        }
        if self.unanswered() == Some(source.provider) {
            return Ok(Some(failed(
                target,
                source,
                RefreshItemStatus::Unavailable,
                "provider_stopped",
            )));
        }
        let outcome = price_source_refresh::refresh_one_source(
            providers, pool, target, source, window, mode, lease,
        )
        .await?;
        if source.provider == MarketDataProvider::NasdaqNordic
            && outcome.item.reason.as_deref()
                == Some(ProviderMissingReason::ProviderUnavailable.as_str())
        {
            self.nasdaq_unanswered = true;
            crate::engine_warn!(
                "market data refresh stops asking an unanswering source run_id={} provider={}",
                lease.run_id,
                source.provider
            );
        }
        Ok(Some(outcome))
    }
}

fn failed(
    target: &RefreshTarget,
    source: &PriceSourceMapping,
    status: RefreshItemStatus,
    reason: &str,
) -> SourceRefreshOutcome {
    SourceRefreshOutcome {
        item: RefreshItem {
            kind: RefreshItemKind::Price,
            instrument_id: Some(target.instrument.id),
            provider: Some(source.provider.to_string()),
            symbol_or_pair: source.provider_symbol.clone(),
            status,
            reason: Some(reason.to_owned()),
            rows_written: 0,
        },
        dividend_item: None,
        failed: true,
    }
}

#[allow(clippy::too_many_arguments)]
async fn refresh_backup(
    providers: &ProviderSet,
    pool: &SqlitePool,
    target: &RefreshTarget,
    source: &PriceSourceMapping,
    supplied: &[MarketDataProvider],
    window: &RefreshWindow,
    mode: RefreshMode,
    lease: &RefreshLease,
) -> Result<Option<SourceRefreshOutcome>, MarketDataError> {
    let instrument = &target.instrument;
    let listing = listing_for(instrument).filter(|listing| {
        is_supported_mapping(instrument, source.provider, &source.provider_symbol, None)
            && listing.provider == source.provider
    });
    let Some(listing) = listing else {
        return Ok(Some(failed(
            target,
            source,
            RefreshItemStatus::Failed,
            "backup_not_supported",
        )));
    };
    let Some(client) = providers.price_provider(source.provider) else {
        return Ok(Some(failed(
            target,
            source,
            RefreshItemStatus::Unavailable,
            "provider_unregistered",
        )));
    };
    let primary = stored_closes(pool, instrument.id, listing.primary, window.end).await?;
    let up_to_date = primary.last().is_some_and(|(date, _)| {
        trading_days_stale(window.end, *date) <= PRIMARY_MAX_AGE_TRADING_DAYS
    });
    if supplied.contains(&listing.primary) && up_to_date {
        return Ok(None);
    }
    // An outage can outlast the window; reach back to where the primary stopped.
    let start = primary.last().map_or(window.start, |(date, _)| {
        window.start.min(*date - Duration::days(COMPARISON_DAYS))
    });
    let request = PriceHistoryRequest {
        symbol: listing.isin.to_owned(),
        asset_class: None,
        quote_currency: Some(listing.currency.to_owned()),
        start,
        end: window.end,
    };
    let missing = match client
        .daily_history(&request)
        .await
        .and_then(|history| missing_days(listing, &request, history.closes, &primary))
    {
        Ok(missing) => missing,
        Err(error) => {
            crate::engine_warn!(
                "market data backup refused instrument_id={} provider={} isin={} range={}..{} run_id={} reason={} message={}",
                instrument.id,
                source.provider,
                listing.isin,
                start,
                window.end,
                lease.run_id,
                error.reason_code(),
                error.message()
            );
            return Ok(Some(failed(
                target,
                source,
                price_source_refresh::provider_error_status(&error),
                error.reason_code(),
            )));
        }
    };
    // The reach back serves the comparison and an ordinary refresh; an explicit
    // backfill writes its own dates only. An unchanged price keeps its row, and
    // with it the fetch time that ties it to a split scale.
    let stored = stored_closes(pool, instrument.id, source.provider, window.end).await?;
    let missing = missing
        .into_iter()
        .filter(|row| mode != RefreshMode::Backfill || row.date >= window.start)
        .filter(|row| !stored.contains(&(row.date, row.close)))
        .collect::<Vec<_>>();

    let rows_written = missing.len();
    let instrument_id = instrument.id;
    market_data_runs::fenced_write(pool, lease.run_id, &lease.owner, |conn| {
        Box::pin(async move {
            for row in missing {
                prices::upsert(
                    &mut *conn,
                    &prices::NewPrice {
                        instrument_id,
                        provider: row.provider,
                        provider_symbol: row.provider_symbol,
                        date: row.date,
                        close: row.close,
                        currency: row.currency,
                        fetched_at: now_iso8601(),
                    },
                )
                .await?;
            }
            Ok::<_, crate::db::RepoError>(())
        })
    })
    .await?
    .map_err(|_| MarketDataError::LeaseLost)?;
    crate::engine_info!(
        "market data backup filled missing days instrument_id={} provider={} isin={} rows={} run_id={}",
        instrument_id,
        source.provider,
        listing.isin,
        rows_written,
        lease.run_id
    );
    Ok(Some(SourceRefreshOutcome {
        item: RefreshItem {
            kind: RefreshItemKind::Price,
            instrument_id: Some(instrument_id),
            provider: Some(source.provider.to_string()),
            symbol_or_pair: source.provider_symbol.clone(),
            status: RefreshItemStatus::Fetched,
            reason: None,
            rows_written,
        },
        dividend_item: None,
        failed: false,
    }))
}

async fn stored_closes(
    pool: &SqlitePool,
    instrument_id: i64,
    provider: MarketDataProvider,
    end: NaiveDate,
) -> Result<Vec<(NaiveDate, Decimal)>, crate::db::RepoError> {
    prices::list_for_instrument_in_range(pool, instrument_id, provider, None, Some(end))
        .await?
        .iter()
        .map(|row| Ok((row.date_value()?, row.close_decimal()?)))
        .collect()
}

/// The days the primary lacks, once the series is shown to be the same product:
/// its price must agree with the latest primary close both sources have, and the
/// scale must not change anywhere in the series.
fn missing_days(
    listing: &BackupListing,
    request: &PriceHistoryRequest,
    mut closes: Vec<DailyClose>,
    primary: &[(NaiveDate, Decimal)],
) -> Result<Vec<DailyClose>, ProviderError> {
    let refuse = |message: String| {
        Err(ProviderError::provider_error(
            listing.provider.as_str(),
            message,
        ))
    };
    if closes.iter().any(|row| {
        row.provider != listing.provider
            || row.provider_symbol != listing.isin
            || row.currency != listing.currency
            || !(request.start..=request.end).contains(&row.date)
    }) {
        return refuse("a price belongs to another listing, currency or period".to_owned());
    }
    let shared = primary.iter().rev().find_map(|(date, close)| {
        let row = closes.iter().find(|row| row.date == *date)?;
        Some((*date, *close, row.close))
    });
    let Some((date, expected, found)) = shared else {
        return refuse("no day in common with the primary source".to_owned());
    };
    if !closes_agree(found, expected, MAX_DEVIATION_PERCENT) {
        return refuse(format!(
            "price {found} on {date} differs too much from the primary close {expected}"
        ));
    }
    closes.sort_by_key(|row| row.date);
    if let Some(pair) = closes
        .windows(2)
        .find(|pair| !closes_agree(pair[0].close, pair[1].close, MAX_DAILY_MOVE_PERCENT))
    {
        return refuse(format!(
            "implausible move from {} on {} to {} on {}",
            pair[0].close, pair[0].date, pair[1].close, pair[1].date
        ));
    }
    Ok(closes
        .into_iter()
        .filter(|row| primary.iter().all(|(date, _)| *date != row.date))
        .collect())
}
