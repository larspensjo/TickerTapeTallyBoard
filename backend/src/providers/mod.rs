use async_trait::async_trait;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fmt,
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;

use crate::domain::currency::subunit_of;

pub mod frankfurter;
pub(crate) mod http;
pub mod morgan_stanley;
pub mod nasdaq_earnings_calendar;
pub mod nasdaq_nordic;
pub use nasdaq_earnings_calendar::{
    EarningsCalendarProvider, FakeEarningsCalendarProvider, NasdaqEarningsCalendarClient,
};
pub mod yahoo;
pub mod yahoo_fundamentals;
pub use yahoo_fundamentals::{
    FakeFundamentalsProvider, FundamentalsProvider, YahooFundamentalsClient,
};

pub use frankfurter::FrankfurterClient;
pub use morgan_stanley::MorganStanleyClient;
pub use nasdaq_nordic::NasdaqNordicClient;
pub use yahoo::{YahooChartClient, YahooSearchClient};

pub const PRICE_PROVIDER_PRECEDENCE: &[MarketDataProvider] = &[
    MarketDataProvider::Yahoo,
    MarketDataProvider::NasdaqNordic,
    MarketDataProvider::MorganStanley,
];
pub const BASE_FX_PROVIDER: FxProvider = FxProvider::Frankfurter;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MarketDataProvider {
    Yahoo,
    NasdaqNordic,
    MorganStanley,
    TwelveData,
    Manual,
}

impl MarketDataProvider {
    pub fn reports_dividends(self) -> bool {
        matches!(self, Self::Yahoo)
    }
    /// Only Yahoo is verified to restate historical closes for splits at fetch time.
    pub fn history_is_split_adjusted_at_fetch(self) -> bool {
        matches!(self, Self::Yahoo)
    }

    pub fn restates_history_for_valuation(self) -> bool {
        matches!(self, Self::Yahoo | Self::NasdaqNordic)
    }

    /// A backup only fills days its instrument has no other price for. It is
    /// asked when the ordinary source fails, never for long history.
    pub fn is_backup(self) -> bool {
        matches!(self, Self::MorganStanley)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yahoo => "YAHOO",
            Self::NasdaqNordic => "NASDAQ_NORDIC",
            Self::MorganStanley => "MORGAN_STANLEY",
            Self::TwelveData => "TWELVE_DATA",
            Self::Manual => "MANUAL",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        match value {
            "YAHOO" => Some(Self::Yahoo),
            "NASDAQ_NORDIC" => Some(Self::NasdaqNordic),
            "MORGAN_STANLEY" => Some(Self::MorganStanley),
            "TWELVE_DATA" => Some(Self::TwelveData),
            "MANUAL" => Some(Self::Manual),
            _ => None,
        }
    }
}

impl fmt::Display for MarketDataProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str((*self).as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FxProvider {
    Frankfurter,
    Yahoo,
    Manual,
}

impl FxProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Frankfurter => "FRANKFURTER",
            Self::Yahoo => "YAHOO",
            Self::Manual => "MANUAL",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        match value {
            "FRANKFURTER" => Some(Self::Frankfurter),
            "YAHOO" => Some(Self::Yahoo),
            "MANUAL" => Some(Self::Manual),
            _ => None,
        }
    }
}

impl fmt::Display for FxProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str((*self).as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderMissingReason {
    SymbolUnmapped,
    NotListed,
    MarketClosed,
    RateLimited,
    ProviderError,
    NoDataInRange,
    PriceInSubunitCurrency,
    /// The provider could not be reached at all: a transport failure or a 5xx.
    /// Distinct from `ProviderError`, which means the provider answered badly
    /// (a malformed body, an unparsable field, a typed error envelope).
    ProviderUnavailable,
}

impl ProviderMissingReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SymbolUnmapped => "symbol_unmapped",
            Self::NotListed => "not_listed",
            Self::MarketClosed => "market_closed",
            Self::RateLimited => "rate_limited",
            Self::ProviderError => "provider_error",
            Self::NoDataInRange => "no_data_in_range",
            Self::PriceInSubunitCurrency => "price_in_subunit_currency",
            Self::ProviderUnavailable => "provider_unavailable",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DailyClose {
    pub provider: MarketDataProvider,
    pub provider_symbol: String,
    pub date: NaiveDate,
    pub close: Decimal,
    pub currency: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DividendCapture {
    NotReported,
    Valid(Vec<crate::domain::opportunity_evidence::dividend_check::DividendEvent>),
    Invalid { reason: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PriceHistory {
    pub closes: Vec<DailyClose>,
    pub dividends: DividendCapture,
}

impl From<Vec<DailyClose>> for PriceHistory {
    fn from(closes: Vec<DailyClose>) -> Self {
        Self {
            closes,
            dividends: DividendCapture::NotReported,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FxRate {
    pub provider: FxProvider,
    pub base: String,
    pub quote: String,
    pub date: NaiveDate,
    pub rate: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolSearchMatch {
    pub provider: MarketDataProvider,
    pub provider_symbol: String,
    pub quote_type: Option<String>,
    pub exchange: Option<String>,
    pub name: Option<String>,
    pub asset_class: Option<String>,
    pub currency: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderError {
    provider: String,
    reason: ProviderMissingReason,
    message: String,
    status: Option<u16>,
    subunit_currency: Option<String>,
}

impl ProviderError {
    pub fn new(
        provider: impl Into<String>,
        reason: ProviderMissingReason,
        message: impl Into<String>,
    ) -> Self {
        Self {
            provider: provider.into(),
            reason,
            message: message.into(),
            status: None,
            subunit_currency: None,
        }
    }

    pub fn with_status(mut self, status: u16) -> Self {
        self.status = Some(status);
        self
    }

    pub fn provider(&self) -> &str {
        &self.provider
    }

    pub fn reason(&self) -> ProviderMissingReason {
        self.reason
    }

    pub fn reason_code(&self) -> &'static str {
        self.reason.as_str()
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn status(&self) -> Option<u16> {
        self.status
    }

    pub fn subunit_currency(&self) -> Option<&str> {
        self.subunit_currency.as_deref()
    }

    pub(crate) fn price_in_subunit_currency(
        provider: &str,
        quoted: &str,
        instrument_currency: &str,
    ) -> Self {
        let quoted_subunit = subunit_of(quoted).map(|_| quoted);
        let subunit = quoted_subunit.unwrap_or(instrument_currency);
        let mut error = Self::new(
            provider,
            ProviderMissingReason::PriceInSubunitCurrency,
            format!("refused quoted currency {quoted:?} with sub-unit currency {subunit:?}"),
        );
        error.subunit_currency = quoted_subunit.map(str::to_owned);
        error
    }

    #[allow(clippy::self_named_constructors)]
    pub fn provider_error(provider: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(provider, ProviderMissingReason::ProviderError, message)
    }

    /// The provider was never reached: connect, TLS, timeout or body-read
    /// failure. Callers use this to report an outage rather than a bad answer.
    pub fn transport(provider: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(
            provider,
            ProviderMissingReason::ProviderUnavailable,
            message,
        )
    }

    pub fn with_http_status(
        provider: impl Into<String>,
        status: u16,
        message: impl Into<String>,
    ) -> Self {
        Self::new(provider, status_to_reason(status), message).with_status(status)
    }
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            Some(status) => write!(
                f,
                "{} [{}:{}]: {}",
                self.provider,
                self.reason_code(),
                status,
                self.message
            ),
            None => write!(
                f,
                "{} [{}]: {}",
                self.provider,
                self.reason_code(),
                self.message
            ),
        }
    }
}

impl std::error::Error for ProviderError {}

pub type ProviderResult<T> = Result<T, ProviderError>;

#[async_trait]
pub trait PriceProvider: Send + Sync {
    async fn daily_history(&self, request: &PriceHistoryRequest) -> ProviderResult<PriceHistory>;
}

#[async_trait]
pub trait FxRateProvider: Send + Sync {
    async fn fx_history(
        &self,
        base: &str,
        quote: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> ProviderResult<Vec<FxRate>>;
}

#[async_trait]
pub trait SymbolSearchProvider: Send + Sync {
    async fn search(&self, query: &str) -> ProviderResult<Vec<SymbolSearchMatch>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PriceHistoryRequest {
    pub symbol: String,
    pub asset_class: Option<String>,
    pub quote_currency: Option<String>,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FxHistoryRequest {
    pub base: String,
    pub quote: String,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolSearchRequest {
    pub query: String,
}

#[derive(Clone)]
pub struct FakePriceProvider {
    provider: MarketDataProvider,
    state: Arc<Mutex<FakePriceProviderState>>,
}

#[derive(Default)]
struct FakePriceProviderState {
    responses: VecDeque<ProviderResult<PriceHistory>>,
    calls: Vec<PriceHistoryRequest>,
    next_call_gate: Option<Arc<Notify>>,
}

impl FakePriceProvider {
    pub fn new() -> Self {
        Self::with_provider(MarketDataProvider::Manual)
    }

    pub fn with_provider(provider: MarketDataProvider) -> Self {
        Self {
            provider,
            state: Arc::new(Mutex::new(FakePriceProviderState::default())),
        }
    }

    pub fn push_response(&self, response: ProviderResult<Vec<DailyClose>>) {
        self.push_history_response(response.map(PriceHistory::from));
    }

    pub fn push_history_response(&self, response: ProviderResult<PriceHistory>) {
        self.state
            .lock()
            .expect("fake price provider mutex poisoned")
            .responses
            .push_back(response);
    }

    pub fn block_next_call_on(&self, gate: Arc<Notify>) {
        self.state
            .lock()
            .expect("fake price provider mutex poisoned")
            .next_call_gate = Some(gate);
    }

    pub fn calls(&self) -> Vec<PriceHistoryRequest> {
        self.state
            .lock()
            .expect("fake price provider mutex poisoned")
            .calls
            .clone()
    }
}

impl Default for FakePriceProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PriceProvider for FakePriceProvider {
    async fn daily_history(&self, request: &PriceHistoryRequest) -> ProviderResult<PriceHistory> {
        let (gate, response) = {
            let mut state = self
                .state
                .lock()
                .expect("fake price provider mutex poisoned");
            state.calls.push(request.clone());
            let gate = state.next_call_gate.take();
            let response = state.responses.pop_front().unwrap_or_else(|| {
                Err(ProviderError::provider_error(
                    self.provider.as_str(),
                    format!("no fake price response configured for {}", request.symbol),
                ))
            });
            (gate, response)
        };

        if let Some(gate) = gate {
            gate.notified().await;
        }

        response
    }
}

#[derive(Clone)]
pub struct FakeFxRateProvider {
    provider: FxProvider,
    state: Arc<Mutex<FakeFxRateProviderState>>,
}

#[derive(Default)]
struct FakeFxRateProviderState {
    responses: VecDeque<ProviderResult<Vec<FxRate>>>,
    calls: Vec<FxHistoryRequest>,
}

impl FakeFxRateProvider {
    pub fn new() -> Self {
        Self::with_provider(FxProvider::Manual)
    }

    pub fn with_provider(provider: FxProvider) -> Self {
        Self {
            provider,
            state: Arc::new(Mutex::new(FakeFxRateProviderState::default())),
        }
    }

    pub fn push_response(&self, response: ProviderResult<Vec<FxRate>>) {
        self.state
            .lock()
            .expect("fake fx provider mutex poisoned")
            .responses
            .push_back(response);
    }

    pub fn calls(&self) -> Vec<FxHistoryRequest> {
        self.state
            .lock()
            .expect("fake fx provider mutex poisoned")
            .calls
            .clone()
    }
}

impl Default for FakeFxRateProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl FxRateProvider for FakeFxRateProvider {
    async fn fx_history(
        &self,
        base: &str,
        quote: &str,
        start: NaiveDate,
        end: NaiveDate,
    ) -> ProviderResult<Vec<FxRate>> {
        let mut state = self.state.lock().expect("fake fx provider mutex poisoned");
        state.calls.push(FxHistoryRequest {
            base: base.to_owned(),
            quote: quote.to_owned(),
            start,
            end,
        });
        state.responses.pop_front().unwrap_or_else(|| {
            Err(ProviderError::provider_error(
                self.provider.as_str(),
                format!("no fake fx response configured for {base}/{quote}"),
            ))
        })
    }
}

#[derive(Clone)]
pub struct FakeSymbolSearchProvider {
    provider: MarketDataProvider,
    state: Arc<Mutex<FakeSymbolSearchProviderState>>,
}

#[derive(Default)]
struct FakeSymbolSearchProviderState {
    responses: VecDeque<ProviderResult<Vec<SymbolSearchMatch>>>,
    calls: Vec<SymbolSearchRequest>,
}

impl FakeSymbolSearchProvider {
    pub fn new() -> Self {
        Self::with_provider(MarketDataProvider::Manual)
    }

    pub fn with_provider(provider: MarketDataProvider) -> Self {
        Self {
            provider,
            state: Arc::new(Mutex::new(FakeSymbolSearchProviderState::default())),
        }
    }

    pub fn push_response(&self, response: ProviderResult<Vec<SymbolSearchMatch>>) {
        self.state
            .lock()
            .expect("fake symbol search provider mutex poisoned")
            .responses
            .push_back(response);
    }

    pub fn calls(&self) -> Vec<SymbolSearchRequest> {
        self.state
            .lock()
            .expect("fake symbol search provider mutex poisoned")
            .calls
            .clone()
    }
}

impl Default for FakeSymbolSearchProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SymbolSearchProvider for FakeSymbolSearchProvider {
    async fn search(&self, query: &str) -> ProviderResult<Vec<SymbolSearchMatch>> {
        let mut state = self
            .state
            .lock()
            .expect("fake symbol search provider mutex poisoned");
        state.calls.push(SymbolSearchRequest {
            query: query.to_owned(),
        });
        state.responses.pop_front().unwrap_or_else(|| {
            Err(ProviderError::provider_error(
                self.provider.as_str(),
                format!("no fake symbol search response configured for {query}"),
            ))
        })
    }
}

fn status_to_reason(status: u16) -> ProviderMissingReason {
    match status {
        404 => ProviderMissingReason::NotListed,
        429 => ProviderMissingReason::RateLimited,
        500..=599 => ProviderMissingReason::ProviderUnavailable,
        _ => ProviderMissingReason::ProviderError,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use chrono::NaiveDate;
    use rust_decimal_macros::dec;

    #[test]
    fn valuation_sources_restate_history() {
        use MarketDataProvider::{Manual, MorganStanley, NasdaqNordic, TwelveData, Yahoo};

        assert!(Yahoo.restates_history_for_valuation());
        assert!(NasdaqNordic.restates_history_for_valuation());
        assert!(!TwelveData.restates_history_for_valuation());
        assert!(!Manual.restates_history_for_valuation());
        assert!(!MorganStanley.restates_history_for_valuation());
    }

    #[test]
    fn only_yahoo_history_is_known_to_be_split_adjusted_at_fetch() {
        assert!(MarketDataProvider::Yahoo.history_is_split_adjusted_at_fetch());
        for provider in [
            MarketDataProvider::NasdaqNordic,
            MarketDataProvider::Manual,
            MarketDataProvider::TwelveData,
        ] {
            assert!(!provider.history_is_split_adjusted_at_fetch());
        }
    }

    #[tokio::test]
    async fn fake_providers_record_calls_and_return_queued_results() {
        let price = FakePriceProvider::with_provider(MarketDataProvider::Yahoo);
        let fx = FakeFxRateProvider::with_provider(FxProvider::Frankfurter);

        price.push_response(Ok(vec![DailyClose {
            provider: MarketDataProvider::Yahoo,
            provider_symbol: "MSFT".to_owned(),
            date: NaiveDate::from_ymd_opt(2026, 6, 12).expect("date should be valid"),
            close: dec!(390.74),
            currency: "USD".to_owned(),
        }]));
        fx.push_response(Ok(vec![FxRate {
            provider: FxProvider::Frankfurter,
            base: "USD".to_owned(),
            quote: "SEK".to_owned(),
            date: NaiveDate::from_ymd_opt(2026, 6, 12).expect("date should be valid"),
            rate: dec!(9.47),
        }]));

        let prices = price
            .daily_history(&PriceHistoryRequest {
                symbol: "MSFT".to_owned(),
                asset_class: None,
                quote_currency: None,
                start: NaiveDate::from_ymd_opt(2026, 6, 10).expect("date should be valid"),
                end: NaiveDate::from_ymd_opt(2026, 6, 12).expect("date should be valid"),
            })
            .await
            .expect("fake price call should succeed");
        assert_eq!(prices.closes.len(), 1);

        let rates = fx
            .fx_history(
                "USD",
                "SEK",
                NaiveDate::from_ymd_opt(2026, 6, 10).expect("date should be valid"),
                NaiveDate::from_ymd_opt(2026, 6, 12).expect("date should be valid"),
            )
            .await
            .expect("fake fx call should succeed");
        assert_eq!(rates.len(), 1);

        assert_eq!(price.calls().len(), 1);
        assert_eq!(price.calls()[0].symbol, "MSFT");
        assert_eq!(fx.calls().len(), 1);
        assert_eq!(fx.calls()[0].base, "USD");
    }

    #[tokio::test]
    async fn fake_symbol_search_provider_records_calls() {
        let search = FakeSymbolSearchProvider::with_provider(MarketDataProvider::Yahoo);
        search.push_response(Ok(vec![SymbolSearchMatch {
            provider: MarketDataProvider::Yahoo,
            provider_symbol: "MSFT".to_owned(),
            quote_type: Some("EQUITY".to_owned()),
            exchange: Some("NMS".to_owned()),
            name: Some("Microsoft Corporation".to_owned()),
            asset_class: None,
            currency: None,
        }]));

        let matches = search.search("US5949181045").await.expect("search");

        assert_eq!(matches[0].provider_symbol, "MSFT");
        assert_eq!(search.calls().len(), 1);
        assert_eq!(search.calls()[0].query, "US5949181045");
    }

    #[test]
    fn provider_error_codes_are_stable() {
        let error = ProviderError::with_http_status(
            MarketDataProvider::Yahoo.as_str(),
            429,
            "too many requests",
        );

        assert_eq!(error.reason(), ProviderMissingReason::RateLimited);
        assert_eq!(error.reason_code(), "rate_limited");
        assert_eq!(error.status(), Some(429));
    }
}
