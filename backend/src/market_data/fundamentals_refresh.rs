use super::{
    fundamentals_source_discovery::{self as discovery, Discovery},
    provider_registry::ProviderSet,
    refresh::{RefreshLease, RefreshTarget},
    refresh_contract::MarketDataError,
    refresh_progress::StepPart,
};
use crate::domain::fundamentals::FundamentalsStatus;
use crate::{
    db::{
        fundamental_values::{self, FetchWrite},
        fundamentals_sources::{self, AttemptStatus, GenerationWrite, LinkOrigin, LinkStatus},
        market_data_runs,
    },
    domain::{
        company_figures::missing_inputs,
        fundamentals::PeriodType,
        report_dates::{self, FetchDecision, FetchTiming},
    },
    providers::{
        yahoo_fundamentals::{
            FundamentalsRequest, CHART_ENDPOINT, REQUEST_SET, TIMESERIES_ENDPOINT,
        },
        ProviderMissingReason,
    },
};
use chrono::{DateTime, NaiveDate};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::{collections::BTreeSet, sync::atomic::Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FundamentalsItemStatus {
    Fetched,
    Skipped,
    Superseded,
    Failed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FundamentalsItem {
    pub instrument_id: i64,
    pub symbol: Option<String>,
    pub status: FundamentalsItemStatus,
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fx_pair: Option<String>,
    /// Groups of company figures the provider answered without.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_inputs: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FundamentalsSummary {
    pub status: FundamentalsStatus,
    // Counts describe instruments; report-currency FX outcomes live in items.
    pub fetched: usize,
    pub skipped: usize,
    pub superseded: usize,
    pub failed: usize,
    pub items: Vec<FundamentalsItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub report_dates: Vec<FundamentalsItem>,
}
impl FundamentalsSummary {
    pub(super) fn push(&mut self, item: FundamentalsItem) {
        self.items.push(item);
        self.recount();
    }

    fn merge_report_dates(&mut self, outcomes: Vec<FundamentalsItem>) {
        self.report_dates = outcomes;
        self.recount();
    }

    fn recount(&mut self) {
        let mut statuses = std::collections::BTreeMap::<i64, FundamentalsItemStatus>::new();
        for item in self
            .items
            .iter()
            .chain(&self.report_dates)
            .filter(|i| i.fx_pair.is_none())
        {
            let status = statuses.entry(item.instrument_id).or_insert(item.status);
            if severity(item.status) > severity(*status) {
                *status = item.status;
            }
        }
        self.fetched = 0;
        self.skipped = 0;
        self.superseded = 0;
        self.failed = 0;
        for status in statuses.values() {
            match status {
                FundamentalsItemStatus::Fetched => self.fetched += 1,
                FundamentalsItemStatus::Skipped => self.skipped += 1,
                FundamentalsItemStatus::Superseded => self.superseded += 1,
                FundamentalsItemStatus::Failed => self.failed += 1,
            }
        }
        let all = || self.items.iter().chain(&self.report_dates);
        self.status = if !all().any(|i| i.status == FundamentalsItemStatus::Failed) {
            if all().any(|i| !i.missing_inputs.is_empty()) {
                FundamentalsStatus::Partial
            } else {
                FundamentalsStatus::Succeeded
            }
        } else if all().any(|i| i.status == FundamentalsItemStatus::Fetched) {
            FundamentalsStatus::Partial
        } else {
            FundamentalsStatus::Failed
        };
    }
}

fn severity(status: FundamentalsItemStatus) -> u8 {
    match status {
        FundamentalsItemStatus::Skipped => 0,
        FundamentalsItemStatus::Fetched => 1,
        FundamentalsItemStatus::Superseded => 2,
        FundamentalsItemStatus::Failed => 3,
    }
}

pub(super) async fn run(
    providers: &ProviderSet,
    pool: &SqlitePool,
    targets: &[RefreshTarget],
    clock: &crate::clock::Clock,
    window: &super::refresh::RefreshWindow,
    lease: &RefreshLease,
    mut attempted_fx: std::collections::BTreeSet<String>,
) -> Result<FundamentalsSummary, MarketDataError> {
    let mut summary = FundamentalsSummary::default();
    let mut fx_failed = merge_fx(
        &mut summary,
        lease,
        super::fx_refresh::complete_report_fx(
            providers,
            pool,
            targets,
            window,
            lease,
            &mut attempted_fx,
        )
        .await,
    )?;
    super::refresh::MarketDataService::publish_prices(pool, lease).await?;
    // Lookup schedules first so a newly learned due date can trigger this run's
    // figures fetch. Presence checks wait until arrived figures have resolved
    // their announcements; discovery may also have found new US identities.
    let mut calendar_run = super::report_calendar_refresh::CalendarRun::default();
    let mut calendar = match super::report_calendar_refresh::refresh(
        providers,
        pool,
        targets,
        clock,
        lease,
        false,
        &calendar_run,
    )
    .await
    {
        Ok(items) => items,
        Err(MarketDataError::LeaseLost) => return Err(MarketDataError::LeaseLost),
        Err(error) => {
            record_failure(&mut summary, lease, &error);
            fx_failed = true;
            vec![]
        }
    };
    match refresh(providers, pool, targets, clock, lease).await {
        Ok(result) => {
            let fx_items = std::mem::take(&mut summary.items);
            summary = result;
            for item in fx_items {
                summary.push(item);
            }
        }
        Err(MarketDataError::LeaseLost) => return Err(MarketDataError::LeaseLost),
        Err(error) => {
            record_failure(&mut summary, lease, &error);
            fx_failed = true;
        }
    }
    calendar_run.attempted_lookups = calendar.iter().map(|item| item.instrument_id).collect();
    match super::report_calendar_refresh::refresh(
        providers,
        pool,
        targets,
        clock,
        lease,
        true,
        &calendar_run,
    )
    .await
    {
        Ok(items) => calendar.extend(items),
        Err(MarketDataError::LeaseLost) => return Err(MarketDataError::LeaseLost),
        Err(error) => {
            record_failure(&mut summary, lease, &error);
            fx_failed = true;
        }
    }
    let figures_fetched = summary
        .items
        .iter()
        .any(|i| i.status == FundamentalsItemStatus::Fetched);
    summary.merge_report_dates(calendar);
    fx_failed |= merge_fx(
        &mut summary,
        lease,
        super::fx_refresh::complete_report_fx(
            providers,
            pool,
            targets,
            window,
            lease,
            &mut attempted_fx,
        )
        .await,
    )?;
    fx_failed |= merge_fx(
        &mut summary,
        lease,
        super::fx_refresh::complete_quarter_end_rates(providers, pool, targets, clock, lease).await,
    )?;
    if fx_failed || summary.failed > 0 {
        summary.status = if summary.fetched == 0 && !figures_fetched {
            FundamentalsStatus::Failed
        } else {
            FundamentalsStatus::Partial
        };
    }
    let stored = summary.clone();
    let run_id = lease.run_id;
    let written = market_data_runs::fenced_write(pool, run_id, &lease.owner, |conn| {
        Box::pin(async move {
            market_data_runs::store_fundamentals_summary(
                conn,
                run_id,
                stored.status,
                market_data_runs::FundamentalsCounts {
                    fetched: stored.fetched as i64,
                    skipped: stored.skipped as i64,
                    superseded: stored.superseded as i64,
                    failed: stored.failed as i64,
                },
            )
            .await
        })
    })
    .await?;
    if written.is_err() {
        return Err(MarketDataError::LeaseLost);
    }
    Ok(summary)
}
fn record_failure(
    summary: &mut FundamentalsSummary,
    lease: &RefreshLease,
    error: &MarketDataError,
) {
    crate::engine_error!("fundamentals operation failure instrument_id=none symbol=none endpoint=repository run_id={} link_generation=none reason=repository_error message={}", lease.run_id, error);
    summary.status = if summary.fetched == 0 {
        FundamentalsStatus::Failed
    } else {
        FundamentalsStatus::Partial
    };
}
fn merge_fx(
    summary: &mut FundamentalsSummary,
    lease: &RefreshLease,
    outcome: Result<Vec<FundamentalsItem>, MarketDataError>,
) -> Result<bool, MarketDataError> {
    match outcome {
        Ok(items) => {
            for item in items {
                summary.push(item);
            }
        }
        Err(MarketDataError::LeaseLost) => return Err(MarketDataError::LeaseLost),
        Err(error) => {
            record_failure(summary, lease, &error);
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn local_day(
    clock: &crate::clock::Clock,
    at: Option<&str>,
) -> Result<Option<NaiveDate>, MarketDataError> {
    at.map(|s| {
        DateTime::parse_from_rfc3339(s)
            .map(|t| clock.local_date(t.to_utc()))
            .map_err(|e| MarketDataError::internal(format!("bad fundamentals timestamp {s}: {e}")))
    })
    .transpose()
}

enum FiguresInputs {
    NotApplicable(fundamentals_sources::Classification),
    Timing {
        today: NaiveDate,
        timing: FetchTiming,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum FiguresDecision {
    NotApplicable(&'static str),
    NotDue,
    Due {
        previous_success_on: Option<NaiveDate>,
    },
}

fn figures_decision(inputs: &FiguresInputs) -> FiguresDecision {
    match inputs {
        FiguresInputs::NotApplicable(classification) => {
            FiguresDecision::NotApplicable(match classification {
                fundamentals_sources::Classification::Fund => "fund_or_etf",
                fundamentals_sources::Classification::Certificate => "certificate",
                _ => "not_a_company",
            })
        }
        FiguresInputs::Timing { today, timing } => {
            match report_dates::fetch_decision(*today, timing) {
                FetchDecision::NotDue => FiguresDecision::NotDue,
                _ => FiguresDecision::Due {
                    previous_success_on: timing.last_success,
                },
            }
        }
    }
}

// The caller reads the link first because even a rate-limited item reports its
// linked symbol. The remaining reads are only needed for applicable items.
async fn read_figures_inputs(
    pool: &SqlitePool,
    clock: &crate::clock::Clock,
    id: i64,
    today: NaiveDate,
    link: Option<&fundamentals_sources::SourceLink>,
) -> Result<FiguresInputs, MarketDataError> {
    if let Some(link) = link.filter(|link| link.definition.status == LinkStatus::NotApplicable) {
        return Ok(FiguresInputs::NotApplicable(link.definition.classification));
    }
    let values = fundamental_values::active_values(pool, id).await?;
    let observed = crate::db::report_announcements::observations(pool, id).await?;
    let latest = values
        .iter()
        .filter(|v| v.input.period_type == PeriodType::Quarter)
        .map(|v| v.input.period_end)
        .max();
    let annual: Vec<_> = values
        .iter()
        .filter(|v| v.input.period_type == PeriodType::Annual)
        .map(|v| v.input.period_end)
        .collect();
    let announcements = crate::db::report_announcements::current(pool, id).await?;
    let real = report_dates::real_report_history(&announcements, &observed);
    let source = crate::domain::company_figures::SourceState {
        classification: link.map_or(fundamentals_sources::Classification::Unknown, |s| {
            s.definition.classification
        }),
        status: link.map_or(LinkStatus::Pending, |s| s.definition.status),
        awaiting_figures: false,
        unreachable: link.is_some_and(|s| s.last_attempt_status == Some(AttemptStatus::Failed)),
        last_success: local_day(clock, link.and_then(|s| s.last_success_at.as_deref()))?,
    };
    let next = report_dates::scheduled_next(
        today,
        report_dates::next_report(today, latest, &annual, &real, &source),
        &announcements,
    );
    let timing = FetchTiming {
        last_attempt: local_day(clock, link.and_then(|s| s.last_attempt_at.as_deref()))?,
        last_success: local_day(clock, link.and_then(|s| s.last_success_at.as_deref()))?,
        previous_failed: link.is_some_and(|s| {
            s.last_attempt_status == Some(AttemptStatus::Failed)
                && matches!(
                    s.last_attempt_reason.as_deref(),
                    Some("rate_limited" | "provider_unavailable")
                )
        }),
        next_report: next.date,
        unresolved_announcement: matches!(
            next.basis,
            Some(
                report_dates::EstimateBasis::CompanyAnnounced
                    | report_dates::EstimateBasis::NasdaqExpected
            )
        ),
        newer_quarter_seen_on: None,
        request_set_changed: link.is_some_and(|s| s.answered_request_set < REQUEST_SET),
    };
    Ok(FiguresInputs::Timing { today, timing })
}

async fn predict_figures(
    pool: &SqlitePool,
    targets: &[RefreshTarget],
    clock: &crate::clock::Clock,
    lease: &RefreshLease,
) -> BTreeSet<i64> {
    let mut predicted = BTreeSet::new();
    for target in targets {
        let today = clock.today();
        let id = target.instrument.id;
        let inputs = async {
            let link = fundamentals_sources::find(pool, id).await?;
            read_figures_inputs(pool, clock, id, today, link.as_ref()).await
        }
        .await;
        match inputs {
            Ok(inputs) if matches!(figures_decision(&inputs), FiguresDecision::Due { .. }) => {
                predicted.insert(id);
            }
            Ok(_) => {}
            Err(_) => crate::engine_warn!(
                "market data refresh prediction failed run_id={} step=company_figures part=figures operation=read_figures_state instrument_id={}",
                lease.run_id,
                id
            ),
        }
    }
    predicted
}

pub(super) async fn refresh(
    providers: &ProviderSet,
    pool: &SqlitePool,
    targets: &[RefreshTarget],
    clock: &crate::clock::Clock,
    lease: &RefreshLease,
) -> Result<FundamentalsSummary, MarketDataError> {
    if providers.fundamentals_provider().is_none() {
        lease
            .progress
            .begin_part(StepPart::Figures, Some(0))
            .finish();
        return Ok(FundamentalsSummary::default());
    }
    let predicted = predict_figures(pool, targets, clock, lease).await;
    let part = lease
        .progress
        .begin_part(StepPart::Figures, Some(predicted.len()));
    let result = fetch_due_figures(providers, pool, targets, clock, lease, &predicted).await;
    part.finish_result(&result);
    result
}

async fn fetch_due_figures(
    providers: &ProviderSet,
    pool: &SqlitePool,
    targets: &[RefreshTarget],
    clock: &crate::clock::Clock,
    lease: &RefreshLease,
    predicted: &BTreeSet<i64>,
) -> Result<FundamentalsSummary, MarketDataError> {
    let mut summary = FundamentalsSummary {
        status: FundamentalsStatus::Succeeded,
        ..Default::default()
    };
    let mut limited = false;
    for target in targets {
        if lease.cancelled.load(Ordering::Acquire) {
            return Err(MarketDataError::LeaseLost);
        }
        let today = clock.today();
        let id = target.instrument.id;
        let mut item = FundamentalsItem {
            instrument_id: id,
            symbol: Some(target.instrument.symbol.clone()),
            status: FundamentalsItemStatus::Skipped,
            reason: None,
            fx_pair: None,
            missing_inputs: vec![],
        };
        let mut generation = 0;
        let result: Result<(), MarketDataError> = async {
            let link = fundamentals_sources::find(pool, id).await?;
            let mut expected = link.as_ref().map(|s| s.token.clone());
            if let Some(symbol) = expected.as_ref().and_then(|t| t.symbol.clone()) {
                item.symbol = Some(symbol);
            }
            generation = expected.as_ref().map_or(0, |t| t.generation);
            if limited {
                item.reason = Some("skipped_rate_limited".to_owned());
                return Ok(());
            }
            let inputs = read_figures_inputs(pool, clock, id, today, link.as_ref()).await?;
            let previous_success_on = match figures_decision(&inputs) {
                FiguresDecision::NotApplicable(reason) => {
                    item.reason = Some(reason.to_owned());
                    return Ok(());
                }
                FiguresDecision::NotDue => {
                    item.reason = Some("not_due".to_owned());
                    return Ok(());
                }
                FiguresDecision::Due {
                    previous_success_on,
                } => previous_success_on,
            };
            let rediscover = link.as_ref().is_none_or(|s| {
                s.definition.origin == LinkOrigin::Discovered
                    && (matches!(
                        s.definition.status,
                        LinkStatus::Pending | LinkStatus::NoMatch | LinkStatus::Ambiguous
                    ) || s.consecutive_empty >= 3
                        || s.last_attempt_reason.as_deref() == Some("not_listed"))
            });
            let (guard, at) = (expected.clone(), clock.now_utc().to_rfc3339());
            let reserved = market_data_runs::fenced_write(pool, lease.run_id, &lease.owner, |conn| {
                Box::pin(async move {
                    fundamental_values::reserve_attempt(conn, id, guard.as_ref(), &at).await
                })
            })
            .await?;
            match reserved {
                Err(_) => return Err(MarketDataError::LeaseLost),
                Ok(GenerationWrite::Superseded) => {
                    item.status = FundamentalsItemStatus::Superseded;
                    item.reason = Some("superseded".to_owned());
                    return Ok(());
                }
                Ok(GenerationWrite::Applied(link)) => {
                    generation = link.token.generation;
                    expected = Some(link.token);
                }
            }
            let result = if rediscover {
                discovery::discover(
                    providers,
                    pool,
                    &target.instrument,
                    today,
                    lease,
                    generation,
                )
                .await
            } else {
                fetch_link(
                    providers,
                    id,
                    link.as_ref().expect("existing link"),
                    today,
                    lease,
                )
                .await
            };
            let mut write = FetchWrite {
                instrument_id: id,
                expected,
                discovery: None,
                verified: None,
                values: Vec::new(),
                splits: Vec::new(),
                at: clock.now_utc().to_rfc3339(),
                seen_on: clock.today(),
                previous_success_on,
                status: AttemptStatus::Failed,
                reason: None,
                answered_request_set: Some(REQUEST_SET),
            };
            match result {
                Ok(found) => {
                    item.symbol = found.definition.symbol.clone();
                    let applicable = found.definition.status == LinkStatus::NotApplicable;
                    write.status = if !discovery::has_quarters(&found.values) {
                        AttemptStatus::Empty
                    } else {
                        AttemptStatus::Succeeded
                    };
                    item.status = if applicable {
                        FundamentalsItemStatus::Skipped
                    } else if discovery::has_quarters(&found.values) {
                        FundamentalsItemStatus::Fetched
                    } else {
                        FundamentalsItemStatus::Failed
                    };
                    item.reason = found.reason;
                    if item.status == FundamentalsItemStatus::Fetched {
                        let missing = missing_inputs(&found.values, today);
                        if !missing.is_empty() {
                            crate::engine_warn!("fundamentals answer incomplete instrument_id={} symbol={:?} endpoint={} run_id={} link_generation={} missing={}", id, item.symbol, TIMESERIES_ENDPOINT, lease.run_id, generation, missing.join(","));
                            item.reason = Some("figures_incomplete".to_owned());
                            item.missing_inputs = missing.into_iter().map(str::to_owned).collect();
                        }
                    }
                    write.reason = item.reason.clone();
                    write.values = found.values;
                    write.splits = found.splits;
                    if rediscover {
                        write.discovery = Some(found.definition);
                    } else {
                        write.verified = Some(found.definition);
                    }
                }
                Err(MarketDataError::FundamentalsProvider(error)) => {
                    limited = error.reason() == ProviderMissingReason::RateLimited;
                    item.status = FundamentalsItemStatus::Failed;
                    item.reason = Some(error.reason_code().to_owned());
                    write.reason = item.reason.clone();
                    // An outage or rate limit is no answer; today's retry rule applies.
                    if matches!(
                        error.reason(),
                        ProviderMissingReason::RateLimited
                            | ProviderMissingReason::ProviderUnavailable
                    ) {
                        write.answered_request_set = None;
                    }
                    if link.is_none() {
                        write.discovery = Some(fundamentals_sources::LinkDefinition::pending());
                    }
                }
                Err(error) => return Err(error),
            }
            if lease.cancelled.load(Ordering::Acquire) {
                return Err(MarketDataError::LeaseLost);
            }
            let result = market_data_runs::fenced_write(pool, lease.run_id, &lease.owner, |conn| {
                Box::pin(async move { fundamental_values::write_fetch(conn, &write).await })
            })
            .await?;
            match result {
                Err(_) => return Err(MarketDataError::LeaseLost),
                Ok(GenerationWrite::Superseded) => {
                    item.status = FundamentalsItemStatus::Superseded;
                    item.reason = Some("superseded".to_owned());
                }
                Ok(GenerationWrite::Applied(_)) => {}
            }
            Ok(())
        }
        .await;
        if lease.cancelled.load(Ordering::Acquire) {
            return Err(MarketDataError::LeaseLost);
        }
        match result {
            Ok(()) => {}
            Err(MarketDataError::LeaseLost) => return Err(MarketDataError::LeaseLost),
            Err(error) => {
                crate::engine_error!("fundamentals operation failure instrument_id={} symbol={:?} endpoint=repository run_id={} link_generation={} reason=repository_error message={}", id, item.symbol, lease.run_id, generation, error);
                item.status = FundamentalsItemStatus::Failed;
                item.reason = Some("repository_error".to_owned());
            }
        }
        crate::engine_info!("fundamentals result instrument_id={} symbol={:?} endpoint={} run_id={} link_generation={} status={:?} reason={:?}", id, item.symbol, TIMESERIES_ENDPOINT, lease.run_id, generation, item.status, item.reason);
        summary.push(item);
        if predicted.contains(&id) {
            lease.progress.advance();
        }
    }
    Ok(summary)
}

async fn fetch_link(
    providers: &ProviderSet,
    instrument_id: i64,
    link: &fundamentals_sources::SourceLink,
    today: NaiveDate,
    lease: &RefreshLease,
) -> Result<Discovery, MarketDataError> {
    let symbol = link
        .definition
        .symbol
        .as_deref()
        .ok_or_else(|| MarketDataError::internal("fetchable link has no symbol"))?;
    let request = FundamentalsRequest {
        symbol: symbol.to_owned(),
        end: today,
    };
    let client = providers.fundamentals_provider().expect("registered");
    let values = client.fetch(&request).await.map_err(|error| {
        discovery::log_failure(
            instrument_id,
            symbol,
            lease,
            link.token.generation,
            TIMESERIES_ENDPOINT,
            &error,
        );
        discovery::provider_error(error)
    })?;
    let listing = client.listing(&request).await.map_err(|error| {
        discovery::log_failure(
            instrument_id,
            symbol,
            lease,
            link.token.generation,
            CHART_ENDPOINT,
            &error,
        );
        discovery::provider_error(error)
    })?;
    let mut definition = link.definition.clone();
    if listing.security_type.is_some()
        && (definition.security_type.is_none()
            || discovery::classify(listing.security_type.as_deref())
                != fundamentals_sources::Classification::Unknown)
    {
        definition.security_type = listing.security_type;
        definition.classification = discovery::classify(definition.security_type.as_deref());
    }
    let has_quarters = discovery::has_quarters(&values);
    if has_quarters && definition.classification == fundamentals_sources::Classification::Unknown {
        definition.classification = fundamentals_sources::Classification::Figures;
    }
    definition.status = if matches!(
        definition.classification,
        fundamentals_sources::Classification::Fund
            | fundamentals_sources::Classification::Certificate
    ) {
        LinkStatus::NotApplicable
    } else if has_quarters {
        LinkStatus::Usable
    } else if definition.status == LinkStatus::Pending {
        LinkStatus::Unavailable
    } else {
        definition.status
    };
    let reason = (!has_quarters).then(|| {
        if definition.classification == fundamentals_sources::Classification::Unknown {
            "security_type_unknown"
        } else {
            "no_quarterly_data"
        }
        .to_owned()
    });
    Ok(Discovery {
        definition,
        values,
        splits: listing.splits,
        reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn figures_decision_is_shared_by_prediction_and_refresh() {
        use fundamentals_sources::Classification::{Certificate, Fund, Unknown};
        for (classification, reason) in [
            (Fund, "fund_or_etf"),
            (Certificate, "certificate"),
            (Unknown, "not_a_company"),
        ] {
            assert_eq!(
                figures_decision(&FiguresInputs::NotApplicable(classification)),
                FiguresDecision::NotApplicable(reason)
            );
        }

        let today = "2026-11-11".parse().unwrap();
        let decide = |last_attempt, last_success, next_report| {
            figures_decision(&FiguresInputs::Timing {
                today,
                timing: FetchTiming {
                    last_attempt,
                    last_success,
                    previous_failed: false,
                    next_report,
                    unresolved_announcement: false,
                    newer_quarter_seen_on: None,
                    request_set_changed: false,
                },
            })
        };
        assert_eq!(
            decide(Some(today), Some(today), None),
            FiguresDecision::NotDue
        );
        assert_eq!(
            decide(None, None, None),
            FiguresDecision::Due {
                previous_success_on: None
            }
        );
        let yesterday = today.pred_opt().unwrap();
        assert_eq!(
            decide(Some(yesterday), Some(yesterday), Some(today)),
            FiguresDecision::Due {
                previous_success_on: Some(yesterday)
            }
        );
    }

    #[test]
    fn date_counts_preserve_figures_items_and_choose_the_worse_outcome() {
        for (figures, dates, expected) in [
            (
                FundamentalsItemStatus::Failed,
                FundamentalsItemStatus::Failed,
                FundamentalsItemStatus::Failed,
            ),
            (
                FundamentalsItemStatus::Fetched,
                FundamentalsItemStatus::Superseded,
                FundamentalsItemStatus::Superseded,
            ),
            (
                FundamentalsItemStatus::Fetched,
                FundamentalsItemStatus::Failed,
                FundamentalsItemStatus::Failed,
            ),
        ] {
            let item = |status, reason: &str| FundamentalsItem {
                instrument_id: 7,
                symbol: Some("TEST".into()),
                status,
                reason: Some(reason.into()),
                fx_pair: None,
                missing_inputs: vec![],
            };
            let mut summary = FundamentalsSummary::default();
            summary.push(item(figures, "figures_reason"));
            summary.merge_report_dates(vec![item(dates, "date_reason")]);
            // Adding an FX result after merging must not change instrument counts.
            summary.push(FundamentalsItem {
                fx_pair: Some("USD/SEK".into()),
                ..item(FundamentalsItemStatus::Fetched, "fx")
            });
            assert_eq!(summary.items[0].status, figures);
            assert_eq!(summary.items[0].reason.as_deref(), Some("figures_reason"));
            assert_eq!(summary.report_dates[0].status, dates);
            assert_eq!(
                summary.fetched + summary.skipped + summary.superseded + summary.failed,
                1
            );
            assert_eq!(
                summary.failed,
                usize::from(expected == FundamentalsItemStatus::Failed)
            );
            assert_eq!(
                summary.superseded,
                usize::from(expected == FundamentalsItemStatus::Superseded)
            );
        }
    }
}
