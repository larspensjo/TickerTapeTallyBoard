//! Morgan Stanley's public product site, the market maker's own quotes for its
//! certificates. The chart feed is undocumented, so every answer is checked
//! against the product page and refused as a whole when anything is unexpected.
use std::{collections::BTreeMap, str::FromStr, time::Duration};

use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, Utc, Weekday};
use reqwest::{Client, Url};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Number;

use crate::domain::closes_agree;

use super::{
    DailyClose, MarketDataProvider, PriceHistoryRequest, ProviderError, ProviderMissingReason,
    ProviderResult,
};

const DEFAULT_BASE_URL: &str = "https://etp.morganstanley.com";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const PROVIDER: MarketDataProvider = MarketDataProvider::MorganStanley;

/// One quote per day for the past year; today's is missing until tomorrow.
const DAILY_PERIOD: &str = "OneYear";
/// Quotes through the day, whose last one is today's price so far.
const INTRADAY_PERIOD: &str = "OneMonth";
/// Neither chart names its product, so they have to agree with each other. On
/// a finished day both end with the same quote.
const MAX_CHART_DIFFERENCE_PERCENT: Decimal = Decimal::from_parts(5, 0, 0, false, 0);

#[derive(Clone)]
pub struct MorganStanleyClient {
    client: Client,
    base_url: String,
}

impl MorganStanleyClient {
    pub fn new() -> Self {
        Self::with_base_url(DEFAULT_BASE_URL)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            client: super::http::build_client_with_timeout(REQUEST_TIMEOUT),
            base_url: base_url.into(),
        }
    }

    fn page_url(&self, isin: &str) -> String {
        self.url(
            &[
                "se",
                "en",
                "alphabeta-trackers",
                "product-details",
                &isin.to_ascii_lowercase(),
            ],
            &[],
        )
    }

    fn chart_url(&self, isin: &str, period: &str) -> String {
        self.url(
            &["SE", "en-GB", "UnitedChart", "ProductChartData"],
            &[("friendlyId", isin), ("period", period)],
        )
    }

    fn url(&self, path: &[&str], query: &[(&str, &str)]) -> String {
        let mut url = Url::parse(self.base_url.trim_end_matches('/'))
            .expect("Morgan Stanley base URL should always parse");
        url.path_segments_mut()
            .expect("Morgan Stanley URL should support path segments")
            .pop_if_empty()
            .extend(path);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        url.to_string()
    }

    async fn get(&self, url: &str) -> ProviderResult<String> {
        let transport = |error: reqwest::Error| {
            ProviderError::transport(PROVIDER.as_str(), format!("request failed: {error}"))
        };
        let response = self.client.get(url).send().await.map_err(transport)?;
        let status = response.status();
        let body = response.text().await.map_err(transport)?;
        if !status.is_success() {
            return Err(ProviderError::with_http_status(
                PROVIDER.as_str(),
                status.as_u16(),
                format!("unexpected answer from {url}"),
            ));
        }
        Ok(body)
    }

    async fn fetch(&self, request: &PriceHistoryRequest) -> ProviderResult<Vec<DailyClose>> {
        let currency = request
            .quote_currency
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| changed("missing expected currency"))?;
        check_product_page(
            &self.get(&self.page_url(&request.symbol)).await?,
            &request.symbol,
            currency,
        )?;
        let daily = self
            .get(&self.chart_url(&request.symbol, DAILY_PERIOD))
            .await?;
        let intraday = self
            .get(&self.chart_url(&request.symbol, INTRADAY_PERIOD))
            .await?;
        closes(request, currency, &daily, &intraday)
    }
}

impl Default for MorganStanleyClient {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl super::PriceProvider for MorganStanleyClient {
    async fn daily_history(
        &self,
        request: &PriceHistoryRequest,
    ) -> ProviderResult<super::PriceHistory> {
        let result = self.fetch(request).await;
        if let Err(error) = &result {
            crate::engine_error!(
                "market data price failure provider={} isin={} range={}..{} reason={} message={}",
                PROVIDER,
                request.symbol,
                request.start,
                request.end,
                error.reason_code(),
                error.message()
            );
        }
        result.map(super::PriceHistory::from)
    }
}

fn changed(message: impl Into<String>) -> ProviderError {
    ProviderError::provider_error(PROVIDER.as_str(), message)
}

/// The chart feed names neither the product nor its ISIN, so the page has to.
fn check_product_page(page: &str, isin: &str, currency: &str) -> ProviderResult<()> {
    for (field, expected) in [("Isin", isin), ("CurrencyIsoCode", currency)] {
        let found = page_field(page, field);
        if found.is_empty() || found.iter().any(|value| *value != expected) {
            return Err(changed(format!(
                "product page shows {field} {found:?}, expected {expected:?}"
            )));
        }
    }
    Ok(())
}

/// The text of every element marked `data-prop="<field>"`.
fn page_field<'a>(page: &'a str, field: &str) -> Vec<&'a str> {
    let marker = format!("data-prop=\"{field}\"");
    page.split(marker.as_str())
        .skip(1)
        .filter_map(|rest| {
            let (_, text) = rest.split_once('>')?;
            Some(text.split_once('<')?.0.trim())
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ChartResponse {
    diagrams: Vec<Diagram>,
    is_normalized: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Diagram {
    data: Vec<(i64, Number)>,
    value_suffix: String,
}

fn closes(
    request: &PriceHistoryRequest,
    currency: &str,
    daily: &str,
    intraday: &str,
) -> ProviderResult<Vec<DailyClose>> {
    let mut by_date = last_quote_by_date(daily, currency)?;
    let intraday = last_quote_by_date(intraday, currency)?;
    let shared = by_date
        .iter()
        .rev()
        .find_map(|(date, close)| Some((*date, *close, *intraday.get(date)?)));
    match shared {
        Some((_, daily, intraday))
            if closes_agree(daily, intraday, MAX_CHART_DIFFERENCE_PERCENT) => {}
        // Both empty is an answer without prices, reported below.
        None if by_date.is_empty() && intraday.is_empty() => {}
        _ => {
            return Err(changed(format!(
                "the two charts do not show the same product: {shared:?}"
            )))
        }
    }
    let last_daily = by_date.keys().next_back().copied();
    // The intraday series only adds the days the daily one has not reached yet.
    by_date.extend(
        intraday
            .into_iter()
            .filter(|(date, _)| last_daily.is_none_or(|last| *date > last)),
    );
    let closes = by_date
        .range(request.start..=request.end)
        .map(|(date, close)| DailyClose {
            provider: PROVIDER,
            provider_symbol: request.symbol.clone(),
            date: *date,
            close: *close,
            currency: currency.to_owned(),
        })
        .collect::<Vec<_>>();
    if closes.is_empty() {
        return Err(ProviderError::new(
            PROVIDER.as_str(),
            ProviderMissingReason::NoDataInRange,
            "no quotes in the requested range",
        ));
    }
    Ok(closes)
}

fn last_quote_by_date(body: &str, currency: &str) -> ProviderResult<BTreeMap<NaiveDate, Decimal>> {
    let response: ChartResponse = serde_json::from_str(body)
        .map_err(|error| changed(format!("unreadable chart: {error}")))?;
    let [diagram] = response.diagrams.as_slice() else {
        return Err(changed(format!(
            "chart has {} series, expected one",
            response.diagrams.len()
        )));
    };
    if response.is_normalized || diagram.value_suffix.trim() != currency {
        return Err(changed(format!(
            "chart is in {:?} (normalized={}), expected {currency:?}",
            diagram.value_suffix, response.is_normalized
        )));
    }
    let mut latest = BTreeMap::<NaiveDate, (DateTime<Utc>, Decimal)>::new();
    for (millis, value) in &diagram.data {
        let time = DateTime::from_timestamp_millis(*millis)
            .ok_or_else(|| changed(format!("invalid quote time {millis}")))?;
        let close = Decimal::from_str(&value.to_string())
            .ok()
            .filter(|close| *close > Decimal::ZERO)
            .ok_or_else(|| changed(format!("invalid quote {value} at {time}")))?;
        if !in_trading_hours(time) {
            continue;
        }
        latest
            .entry(time.date_naive())
            .and_modify(|entry| {
                if time >= entry.0 {
                    *entry = (time, close);
                }
            })
            .or_insert((time, close));
    }
    Ok(latest
        .into_iter()
        .map(|(date, (_, close))| (date, close))
        .collect())
}

/// On market holidays the feed repeats the previous quote just before the usual
/// opening (05:57 UTC in summer, 06:57 in winter). Stockholm trades 09:00-17:30,
/// so 07:00-16:45 UTC covers both halves of the year and leaves those out.
fn in_trading_hours(time: DateTime<Utc>) -> bool {
    let at = |hour, minute| NaiveTime::from_hms_opt(hour, minute, 0).expect("constant time");
    !matches!(time.weekday(), Weekday::Sat | Weekday::Sun)
        && (at(7, 0)..=at(16, 45)).contains(&time.time())
}

#[cfg(test)]
mod tests;
