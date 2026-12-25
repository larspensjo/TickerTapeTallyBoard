use super::*;
use crate::{
    db::RepoError,
    domain::{
        company_figures::{LocatedClose, QuarterEndClose},
        LedgerTransaction,
    },
};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};

type FxReads = BTreeMap<(String, NaiveDate), Option<FxRate>>;

#[derive(Clone, Copy)]
pub enum LoadScope<'a> {
    Stock,
    Holdings(&'a [LedgerTransaction]),
    Evidence(&'a [LedgerTransaction]),
    EvidenceWithPriceSources {
        ledger: &'a [LedgerTransaction],
        price_sources: &'a [effective_prices::PriceSourceMapping],
    },
}

pub struct Loaded {
    pub figures: CompanyFigures,
    pub next_report: ReportDate,
    pub source: SourceState,
    pub link: Option<fundamentals_sources::SourceLink>,
    pub latest: Option<NaiveDate>,
    pub annual: Vec<NaiveDate>,
    pub last_report: ReportDate,
    pub app_next_report: ReportDate,
    pub observations: Vec<report_dates::Observation>,
    pub earliest_first_seen: Option<NaiveDate>,
    pub provider_splits: Vec<NaiveDate>,
}

pub(super) fn local_date(
    clock: &crate::clock::Clock,
    id: i64,
    at: &str,
) -> Result<NaiveDate, ApiError> {
    let timestamp = chrono::DateTime::parse_from_rfc3339(at).map_err(|e| {
        ApiError::internal(format!(
            "invalid fundamentals timestamp instrument_id={id}: {e}"
        ))
    })?;
    Ok(clock.local_date(timestamp.into()))
}

pub async fn load_inputs(
    pool: &SqlitePool,
    instrument: &instruments::InstrumentRow,
    today: NaiveDate,
    clock: &crate::clock::Clock,
    loaded_price: Option<&PriceSnapshot>,
    loaded_fx: Option<&FxSnapshot>,
    scope: LoadScope<'_>,
) -> Result<Loaded, ApiError> {
    let ledger = match scope {
        LoadScope::Stock => None,
        LoadScope::Holdings(ledger)
        | LoadScope::Evidence(ledger)
        | LoadScope::EvidenceWithPriceSources { ledger, .. } => Some(ledger),
    };
    let id = instrument.id;
    let stored = fundamental_values::active_values(pool, id).await?;
    let (link, state) = if ledger.is_some() {
        (None, fundamentals_sources::figures_state(pool, id).await?)
    } else {
        let link = fundamentals_sources::find(pool, id).await?;
        let state = link.as_ref().map(fundamentals_sources::FiguresState::from);
        (link, state)
    };
    let awaiting = stored.is_empty()
        && !state
            .as_ref()
            .is_some_and(|s| s.status == LinkStatus::NotApplicable)
        && state.as_ref().is_none_or(|s| {
            s.last_attempt_status.is_none() || s.last_attempt_status == Some(AttemptStatus::Failed)
        })
        && fundamental_values::has_set_aside_values(pool, id).await?;
    let mut source = SourceState {
        classification: state
            .as_ref()
            .map_or(Classification::Unknown, |s| s.classification),
        status: state.as_ref().map_or(LinkStatus::Pending, |s| s.status),
        awaiting_figures: awaiting,
        unreachable: state
            .as_ref()
            .is_some_and(|s| s.last_attempt_status == Some(AttemptStatus::Failed)),
        last_success: state
            .as_ref()
            .and_then(|s| s.last_success_at.as_deref())
            .map(|at| local_date(clock, id, at))
            .transpose()?,
    };
    let loaded_sources;
    let price_sources = match scope {
        LoadScope::EvidenceWithPriceSources { price_sources, .. } => price_sources,
        _ => {
            loaded_sources = effective_prices::enabled_price_sources(pool, id).await?;
            &loaded_sources
        }
    };
    if price_sources
        .iter()
        .any(|s| s.asset_class.as_deref() == Some("TRACKER_CERTIFICATES"))
    {
        source.classification = Classification::Certificate;
    }
    let values = stored
        .into_iter()
        .map(|v| {
            let fetched_on = local_date(clock, id, &v.updated_at)?;
            Ok(ReportedValue {
                input: v.input,
                fetched_on,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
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
    // Only evidence needs the absence baseline across annual and quarterly periods.
    // Holdings must not decode unrelated annual observations or panel metadata.
    let observation_type = match scope {
        LoadScope::Evidence(_) | LoadScope::EvidenceWithPriceSources { .. } => None,
        _ => Some(PeriodType::Quarter),
    };
    let period_observations =
        fundamental_values::active_observations(pool, id, observation_type).await?;
    let earliest_first_seen = period_observations.iter().map(|o| o.first_seen_on).min();
    let observations: Vec<_> = period_observations
        .into_iter()
        .filter(|o| o.period_type == PeriodType::Quarter)
        .map(|o| report_dates::Observation {
            period_end: o.period_end,
            first_seen: o.first_seen_on,
            absent_on: o.absent_fetch_on,
        })
        .collect();
    let history = report_dates::real_report_history(&announcements, &observations);
    let app_next_report = report_dates::next_report(today, latest, &annual, &history, &source);
    let next_report = report_dates::scheduled_next(today, app_next_report.clone(), &announcements);
    let (_, last_report) =
        report_dates::report_dates(today, latest, &annual, &observations, &source);
    let last_report =
        report_dates::confirmed_last(today, last_report, &announcements, &observations);
    let price = loaded_price.map(|p| Price {
        date: p.date,
        close: p.close,
        currency: p.currency.clone(),
        stale: matches!(p.freshness, DataFreshness::WarningStale { .. }),
    });
    let evidence_date = values
        .iter()
        .filter(|v| v.input.metric == Metric::MarketCap)
        .map(|v| v.input.period_end)
        .max();
    let evidence_price = match evidence_date {
        Some(d) if price.as_ref().is_some_and(|p| p.date <= d) => price.clone(),
        Some(d) => effective_prices::effective_latest_on_or_before(pool, id, d)
            .await?
            .map(|p| Price {
                date: p.date,
                close: p.close,
                currency: p.currency,
                stale: false,
            }),
        None => None,
    };
    // Read FX only for crossings used by the ratios or independent unit evidence.
    // Same-currency figures require no FX, and each (currency, date) is read once.
    let mut requests = BTreeSet::new();
    if let Some(price) = &price {
        for currency in values
            .iter()
            .filter(|v| {
                matches!(
                    v.input.period_type,
                    PeriodType::Quarter | PeriodType::Annual
                )
            })
            .filter(|v| {
                latest.is_some_and(|end| {
                    v.input.period_end <= end && (end - v.input.period_end).num_days() <= 300
                })
            })
            .filter_map(|v| v.input.currency.as_deref())
            .filter(|c| *c != price.currency)
        {
            requests.insert((currency.to_owned(), price.date));
            requests.insert((price.currency.clone(), price.date));
        }
    }
    if let (Some(evidence), Some(price)) = (
        values
            .iter()
            .filter(|v| v.input.metric == Metric::MarketCap)
            .max_by_key(|v| v.input.period_end),
        &evidence_price,
    ) {
        if let Some(currency) = evidence
            .input
            .currency
            .as_deref()
            .filter(|c| *c != price.currency)
        {
            requests.insert((currency.to_owned(), evidence.input.period_end));
            requests.insert((price.currency.clone(), evidence.input.period_end));
        }
    }
    let mut fx = Vec::new();
    // Share reads by request date. Keep the historical rates out of headline inputs.
    let mut stock_fx_reads = matches!(scope, LoadScope::Stock).then(FxReads::new);
    for (currency, date) in requests.into_iter().filter(|(c, _)| needs_stored_fx(c)) {
        let rate = if let Some(f) = loaded_fx.filter(|f| {
            f.base == currency
                && f.quote == "SEK"
                && f.date <= date
                && price.as_ref().is_some_and(|p| p.date == date)
        }) {
            Some(FxRate {
                currency: currency.clone(),
                date: f.date,
                sek_per_unit: f.rate,
            })
        } else {
            read_fx(pool, &currency, date).await?
        };
        if let Some(reads) = &mut stock_fx_reads {
            reads.insert((currency, date), rate.clone());
        }
        fx.extend(rate);
    }
    let provider_splits: Vec<_> = fundamental_values::active_splits(pool, id)
        .await?
        .iter()
        .map(|s| s.date)
        .collect();
    let mut splits = provider_splits.clone();
    if let Some(ledger) = ledger {
        splits.extend(
            ledger
                .iter()
                .filter(|t| t.kind == TransactionKind::Split)
                .map(|t| t.trade_date),
        );
    } else {
        splits.extend(
            transactions::ledger_for_instrument(pool, id)
                .await?
                .iter()
                .filter(|t| t.kind == TransactionKind::Split)
                .map(|t| t.trade_date),
        );
    }
    let quarter_closes = match &mut stock_fx_reads {
        Some(reads) => {
            let ends = company_figures::card_quarter_ends(&values);
            load_quarter_closes(
                pool,
                id,
                today,
                price_sources,
                &values,
                &splits,
                ends,
                reads,
            )
            .await?
        }
        // Without a recent market value the unit check needs the latest quarter end.
        None => match company_figures::book_check_quarter(values.iter().map(|v| &v.input), today) {
            Some(end) => {
                load_quarter_closes(
                    pool,
                    id,
                    today,
                    price_sources,
                    &values,
                    &splits,
                    vec![end],
                    &mut FxReads::new(),
                )
                .await?
            }
            None => Vec::new(),
        },
    };
    let input = Inputs {
        today,
        values: &values,
        splits: &splits,
        price: price.as_ref(),
        quarter_closes: &quarter_closes,
        evidence_price: evidence_price.as_ref(),
        fx: &fx,
        source: &source,
        next_report: next_report.expectation(),
    };
    let figures = match scope {
        LoadScope::Stock => company_figures::compute_card(&input),
        _ => company_figures::compute_holdings(&input),
    };
    Ok(Loaded {
        figures,
        next_report,
        source,
        link,
        latest,
        annual,
        last_report,
        app_next_report,
        observations,
        earliest_first_seen,
        provider_splits,
    })
}

fn needs_stored_fx(currency: &str) -> bool {
    currency != "SEK" && company_figures::ECB_CURRENCIES.contains(&currency)
}

async fn read_fx(
    pool: &SqlitePool,
    currency: &str,
    date: NaiveDate,
) -> Result<Option<FxRate>, RepoError> {
    fx_rates::find_latest_on_or_before(pool, currency, "SEK", BASE_FX_PROVIDER, date)
        .await?
        .map(|row| {
            Ok(FxRate {
                currency: currency.to_owned(),
                date: row.date_value()?,
                sek_per_unit: row.rate_decimal()?,
            })
        })
        .transpose()
}

#[allow(clippy::too_many_arguments)]
async fn load_quarter_closes(
    pool: &SqlitePool,
    instrument_id: i64,
    today: NaiveDate,
    price_sources: &[effective_prices::PriceSourceMapping],
    values: &[ReportedValue],
    splits: &[NaiveDate],
    ends: Vec<NaiveDate>,
    fx_reads: &mut FxReads,
) -> Result<Vec<QuarterEndClose>, ApiError> {
    let mut closes = Vec::with_capacity(ends.len());
    for period_end in ends {
        let located =
            effective_prices::effective_quarter_end_close(pool, instrument_id, period_end, price_sources)
                .await
                .map_err(|error| {
                    ApiError::internal(format!(
                        "quarter-end close lookup failed instrument_id={instrument_id} period_end={period_end}: {error}"
                    ))
                })?;
        closes.push(QuarterEndClose {
            period_end,
            close: located.map(|located| LocatedClose {
                price: Price {
                    date: located.candidate.date,
                    close: located.candidate.close,
                    currency: located.candidate.currency,
                    stale: false,
                },
                provider: located.candidate.source,
                fetched_on: located.fetched_at.date_naive(),
                split_adjusted_at_fetch: located.provider.history_is_split_adjusted_at_fetch(),
                fx: Vec::new(),
            }),
        });
    }

    let historical_splits: Vec<_> = splits.iter().copied().filter(|s| *s <= today).collect();
    let quarters = company_figures::card_quarters(values, &historical_splits);
    for entry in &mut closes {
        let Some(quarter) = quarters.iter().find(|q| q.period_end == entry.period_end) else {
            continue;
        };
        let Some(close) = entry.close.as_mut() else {
            continue;
        };
        let Some(report) = quarter
            .currency
            .as_deref()
            .filter(|report| !quarter.missing && *report != close.price.currency)
        else {
            continue;
        };
        let period_end = entry.period_end;
        let date = close.price.date;
        for currency in [report, close.price.currency.as_str()]
            .into_iter()
            .filter(|currency| needs_stored_fx(currency))
        {
            let rate = match fx_reads.entry((currency.to_owned(), date)) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(slot) => {
                    let rate = read_fx(pool, currency, date).await.inspect_err(|error| {
                        crate::engine_error!(
                            "quarter-end close FX lookup failed instrument_id={instrument_id} period_end={period_end} currency={currency} close_date={date}: {error}"
                        );
                    })?;
                    slot.insert(rate)
                }
            };
            close.fx.extend(rate.clone());
        }
    }
    Ok(closes)
}
