use super::multi_provider::{empty_search, map_nasdaq_symbol, silent_fake_price};
use super::*;
use crate::market_data::effective_prices;
use rust_decimal::Decimal;

const ISIN: &str = "JE00BJ7HNC92";
const NASDAQ: MarketDataProvider = MarketDataProvider::NasdaqNordic;
const BACKUP: MarketDataProvider = MarketDataProvider::MorganStanley;

fn june(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 6, day).expect("date")
}

fn close(provider: MarketDataProvider, symbol: &str, day: u32, close: &str) -> DailyClose {
    DailyClose {
        provider,
        provider_symbol: symbol.to_owned(),
        date: june(day),
        close: close.parse().expect("close"),
        currency: "SEK".to_owned(),
    }
}

fn nasdaq_close(day: u32, value: &str) -> DailyClose {
    close(NASDAQ, "TX2997672", day, value)
}

fn backup_close(day: u32, value: &str) -> DailyClose {
    close(BACKUP, ISIN, day, value)
}

fn silence() -> ProviderError {
    ProviderError::transport("NASDAQ_NORDIC", "timed out")
}

struct Fixture {
    pool: SqlitePool,
    service: MarketDataService,
    nasdaq: FakePriceProvider,
    backup: FakePriceProvider,
}

impl Fixture {
    async fn new() -> Self {
        let nasdaq = FakePriceProvider::with_provider(NASDAQ);
        let backup = FakePriceProvider::with_provider(BACKUP);
        let service = MarketDataService::with_provider_registry(
            ProviderRegistry::new()
                .with_price_provider(MarketDataProvider::Yahoo, silent_fake_price())
                .with_price_provider(NASDAQ, nasdaq.clone())
                .with_price_provider(BACKUP, backup.clone())
                .with_symbol_search_provider(
                    MarketDataProvider::Yahoo,
                    empty_search(MarketDataProvider::Yahoo),
                )
                .with_fx_provider(FakeFxRateProvider::with_provider(FxProvider::Frankfurter)),
        );
        Self {
            pool: db::memory_pool().await.expect("memory pool"),
            service,
            nasdaq,
            backup,
        }
    }

    async fn holding(&self, isin: &str, orderbook: &str) -> i64 {
        let id = instrument_with_isin(&self.pool, isin, "AVANZA", "SEK", isin).await;
        buy(&self.pool, id, "2026-06-01", 10, "100", "SEK", None).await;
        map_nasdaq_symbol(
            &self.pool,
            id,
            orderbook,
            "TRACKER_CERTIFICATES",
            "SEK",
            true,
        )
        .await;
        id
    }

    /// The certificate, last priced by Nasdaq at 100 on 9 June.
    async fn certificate(&self) -> i64 {
        let id = self.holding(ISIN, "TX2997672").await;
        for (day, value) in [(8, "99"), (9, "100")] {
            let row = nasdaq_close(day, value);
            prices::upsert(
                &self.pool,
                &prices::NewPrice {
                    instrument_id: id,
                    provider: row.provider,
                    provider_symbol: row.provider_symbol,
                    date: row.date,
                    close: row.close,
                    currency: row.currency,
                    fetched_at: "2026-06-09T18:00:00Z".to_owned(),
                },
            )
            .await
            .expect("stored close");
        }
        id
    }

    async fn backfill(&self, start: &str, end: &str) {
        self.service
            .refresh(
                &self.pool,
                &Clock::fixed(june(30)),
                RefreshTrigger::Manual,
                RefreshPricesRequest {
                    mode: RefreshMode::Backfill,
                    start_date: Some(start.to_owned()),
                    end_date: Some(end.to_owned()),
                },
            )
            .await
            .expect("backfill");
    }

    async fn refresh_on(&self, day: NaiveDate) -> RefreshPricesResponse {
        self.service
            .refresh(
                &self.pool,
                &Clock::fixed(day),
                RefreshTrigger::Manual,
                RefreshPricesRequest {
                    mode: RefreshMode::Latest,
                    start_date: None,
                    end_date: None,
                },
            )
            .await
            .expect("refresh")
    }

    async fn series(&self, id: i64) -> Vec<(NaiveDate, String, Decimal)> {
        effective_prices::effective_series(&self.pool, id, "SEK", None, None)
            .await
            .expect("series")
            .into_iter()
            .map(|row| (row.date, row.source.as_str().to_owned(), row.close))
            .collect()
    }

    async fn stored(&self, id: i64, provider: MarketDataProvider) -> Vec<(NaiveDate, Decimal)> {
        prices::list_for_instrument_in_range(&self.pool, id, provider, None, None)
            .await
            .expect("stored")
            .iter()
            .map(|row| {
                (
                    row.date_value().expect("date"),
                    row.close_decimal().expect("close"),
                )
            })
            .collect()
    }
}

fn item(
    response: &RefreshPricesResponse,
    id: i64,
    provider: MarketDataProvider,
) -> Option<&RefreshItem> {
    response.items.iter().find(|item| {
        item.kind == RefreshItemKind::Price
            && item.instrument_id == Some(id)
            && item.provider.as_deref() == Some(provider.as_str())
    })
}

#[tokio::test]
async fn backup_fills_only_missing_days_and_nasdaq_takes_over_again() {
    let f = Fixture::new().await;
    let id = f.certificate().await;
    f.nasdaq.push_response(Err(silence()));
    f.backup.push_response(Ok(vec![
        backup_close(8, "98.5"),
        backup_close(9, "100.5"),
        backup_close(10, "103"),
        backup_close(11, "104"),
    ]));

    let response = f.refresh_on(june(11)).await;

    assert_eq!(response.status, RefreshRunStatus::Partial);
    assert_eq!(
        item(&response, id, BACKUP).expect("backup item").status,
        RefreshItemStatus::Fetched
    );
    assert_eq!(
        f.stored(id, NASDAQ).await,
        [(june(8), dec!(99)), (june(9), dec!(100))]
    );
    assert_eq!(
        f.stored(id, BACKUP).await,
        [(june(10), dec!(103)), (june(11), dec!(104))]
    );
    let nordic = NASDAQ.to_string();
    let backup = BACKUP.to_string();
    assert_eq!(
        f.series(id).await,
        [
            (june(8), nordic.clone(), dec!(99)),
            (june(9), nordic.clone(), dec!(100)),
            (june(10), backup.clone(), dec!(103)),
            (june(11), backup, dec!(104)),
        ]
    );
    let asked = &f.backup.calls()[0];
    assert_eq!(asked.symbol, ISIN);
    assert_eq!(asked.quote_currency.as_deref(), Some("SEK"));

    f.nasdaq.push_response(Ok(vec![
        nasdaq_close(10, "102.9"),
        nasdaq_close(11, "104.1"),
        nasdaq_close(12, "105"),
    ]));
    let response = f.refresh_on(june(12)).await;

    assert_eq!(response.status, RefreshRunStatus::Succeeded);
    assert_eq!(f.backup.calls().len(), 1, "an answering Nasdaq is enough");
    assert!(item(&response, id, BACKUP).is_none());
    let series = f.series(id).await;
    assert!(series.iter().all(|(_, source, _)| *source == nordic));
    assert_eq!(series.last(), Some(&(june(12), nordic, dec!(105))));
}

#[tokio::test]
async fn an_empty_nasdaq_answer_also_brings_in_the_backup() {
    let f = Fixture::new().await;
    let id = f.certificate().await;
    f.nasdaq.push_response(Ok(Vec::new()));
    f.backup
        .push_response(Ok(vec![backup_close(9, "100"), backup_close(10, "101")]));
    f.refresh_on(june(10)).await;
    assert_eq!(f.stored(id, BACKUP).await, [(june(10), dec!(101))]);
}

#[tokio::test]
async fn an_outage_longer_than_the_refresh_window_is_filled_from_where_it_began() {
    let f = Fixture::new().await;
    let id = f.certificate().await;
    f.nasdaq.push_response(Err(silence()));
    f.backup
        .push_response(Ok(vec![backup_close(9, "100"), backup_close(10, "101")]));
    f.refresh_on(NaiveDate::from_ymd_opt(2026, 9, 1).expect("date"))
        .await;
    assert!(f.backup.calls()[0].start <= june(9));
    assert_eq!(f.stored(id, BACKUP).await, [(june(10), dec!(101))]);
}

#[tokio::test]
async fn a_failing_or_doubtful_backup_keeps_the_last_price() {
    let in_euro = DailyClose {
        currency: "EUR".to_owned(),
        ..backup_close(10, "101")
    };
    let another = close(BACKUP, "JE00BJ7HND00", 10, "101");
    for (answer, status) in [
        (
            Err(ProviderError::transport("MORGAN_STANLEY", "timed out")),
            RefreshItemStatus::Unavailable,
        ),
        (
            Err(ProviderError::with_http_status(
                "MORGAN_STANLEY",
                403,
                "refused",
            )),
            RefreshItemStatus::Failed,
        ),
        // Another scale on the day both sources have.
        (
            Ok(vec![backup_close(9, "106"), backup_close(10, "107")]),
            RefreshItemStatus::Failed,
        ),
        // The scale changes only after the day both sources have.
        (
            Ok(vec![backup_close(9, "100"), backup_close(10, "10000")]),
            RefreshItemStatus::Failed,
        ),
        (
            Ok(vec![
                backup_close(9, "100"),
                backup_close(10, "79228162514264337593543950335"),
            ]),
            RefreshItemStatus::Failed,
        ),
        // Nothing to compare with.
        (Ok(vec![backup_close(10, "101")]), RefreshItemStatus::Failed),
        (
            Ok(vec![backup_close(9, "100"), in_euro]),
            RefreshItemStatus::Failed,
        ),
        (
            Ok(vec![backup_close(9, "100"), another]),
            RefreshItemStatus::Failed,
        ),
    ] {
        let f = Fixture::new().await;
        let id = f.certificate().await;
        f.nasdaq.push_response(Err(silence()));
        f.backup.push_response(answer);

        let response = f.refresh_on(june(10)).await;

        assert_eq!(
            item(&response, id, BACKUP).expect("backup item").status,
            status
        );
        assert!(f.stored(id, BACKUP).await.is_empty());
        assert_eq!(
            f.series(id).await.last(),
            Some(&(june(9), NASDAQ.to_string(), dec!(100)))
        );
        // The last price stays in use, so its age still shows as a warning.
        let mapping = provider_symbols::find_by_instrument_provider(&f.pool, id, BACKUP)
            .await
            .expect("lookup")
            .expect("mapping");
        assert!(mapping.enabled, "a failure must not switch the backup off");
    }
}

#[tokio::test]
async fn nasdaq_is_asked_for_prices_once_when_it_does_not_answer() {
    let f = Fixture::new().await;
    let other = f.holding("SE0000108656", "TX69").await;
    let id = f.certificate().await;
    f.nasdaq.push_response(Err(silence()));
    f.backup
        .push_response(Ok(vec![backup_close(9, "100"), backup_close(10, "101")]));

    let response = f.refresh_on(june(10)).await;

    assert_eq!(
        f.nasdaq.calls().len(),
        1,
        "neither the next holding nor the history step may ask again"
    );
    let skipped = [other, id]
        .into_iter()
        .filter_map(|id| item(&response, id, NASDAQ))
        .filter(|item| item.reason.as_deref() == Some("provider_stopped"))
        .collect::<Vec<_>>();
    assert_eq!(skipped.len(), 1);
    assert_eq!(skipped[0].status, RefreshItemStatus::Unavailable);
    assert_eq!(
        f.stored(id, BACKUP).await,
        [(june(10), dec!(101))],
        "the certificate gets its backup price also when its own request was skipped"
    );
    assert!(item(&response, other, BACKUP).is_none());

    // The stop lasts for one refresh only.
    f.nasdaq.push_response(Err(silence()));
    f.backup.push_response(Err(silence()));
    f.refresh_on(june(11)).await;
    assert_eq!(f.nasdaq.calls().len(), 2);
}

#[tokio::test]
async fn an_answered_refusal_does_not_stop_the_next_nasdaq_request() {
    let f = Fixture::new().await;
    f.holding("SE0000108656", "TX69").await;
    f.holding("SE0000115446", "TX70").await;
    for _ in 0..4 {
        f.nasdaq
            .push_response(Err(ProviderError::provider_error("NASDAQ_NORDIC", "bad")));
    }
    f.refresh_on(june(10)).await;
    let mut asked = f
        .nasdaq
        .calls()
        .into_iter()
        .map(|call| call.symbol)
        .collect::<Vec<_>>();
    asked.dedup();
    assert!(asked.contains(&"TX69".to_owned()) && asked.contains(&"TX70".to_owned()));
}

#[tokio::test]
async fn long_history_is_never_requested_from_the_backup() {
    let f = Fixture::new().await;
    let id = f.certificate().await;
    f.nasdaq.push_response(Err(silence()));
    f.backup.push_response(Ok(vec![
        backup_close(9, "100"),
        backup_close(10, "101"),
        backup_close(11, "102"),
    ]));
    f.refresh_on(june(11)).await;
    assert_eq!(f.backup.calls().len(), 1);

    // Nasdaq answers without today's close, so the backup's price is still the latest.
    f.nasdaq.push_response(Ok(vec![nasdaq_close(10, "101")]));
    f.nasdaq.push_response(Ok(vec![nasdaq_close(8, "99")]));
    f.refresh_on(june(11)).await;
    assert_eq!(f.backup.calls().len(), 1);
    assert_eq!(f.nasdaq.calls().len(), 3, "Nasdaq keeps the history step");
    assert_eq!(
        f.series(id).await.last(),
        Some(&(june(11), BACKUP.to_string(), dec!(102)))
    );
}

#[tokio::test]
async fn a_nasdaq_answer_that_lacks_recent_days_brings_in_the_backup() {
    let f = Fixture::new().await;
    let id = f.certificate().await;
    f.nasdaq.push_response(Ok(vec![nasdaq_close(9, "100")]));
    f.backup.push_response(Ok(vec![
        backup_close(9, "100"),
        backup_close(10, "101"),
        backup_close(11, "102"),
    ]));
    f.refresh_on(june(11)).await;
    assert_eq!(
        f.stored(id, BACKUP).await,
        [(june(10), dec!(101)), (june(11), dec!(102))]
    );
}

#[tokio::test]
async fn a_backfill_writes_only_its_own_dates_and_unchanged_prices_keep_their_row() {
    let f = Fixture::new().await;
    let id = f.certificate().await;
    let answer = || {
        Ok((9..=12)
            .map(|day| backup_close(day, &(91 + day).to_string()))
            .collect())
    };
    f.nasdaq.push_response(Err(silence()));
    f.backup.push_response(answer());
    f.backfill("2026-06-11", "2026-06-12").await;
    assert_eq!(
        f.stored(id, BACKUP).await,
        [(june(11), dec!(102)), (june(12), dec!(103))]
    );

    sqlx::query("UPDATE prices SET fetched_at = 'before' WHERE provider = 'MORGAN_STANLEY'")
        .execute(&f.pool)
        .await
        .expect("mark");
    f.nasdaq.push_response(Err(silence()));
    f.backup.push_response(answer());
    f.refresh_on(june(12)).await;
    let kept = prices::list_for_instrument_in_range(&f.pool, id, BACKUP, None, None)
        .await
        .expect("rows")
        .iter()
        .map(|row| row.fetched_at == "before")
        .collect::<Vec<_>>();
    assert_eq!(kept, [false, true, true], "only 10 June is new");
}

#[tokio::test]
async fn connecting_the_backup_never_changes_an_existing_choice() {
    let f = Fixture::new().await;
    let id = f.certificate().await;
    let mapping = |enabled| provider_symbols::NewProviderSymbol {
        instrument_id: id,
        provider: BACKUP,
        provider_symbol: ISIN.to_owned(),
        asset_class: None,
        currency: Some("SEK".to_owned()),
        enabled,
        created_at: now_iso8601(),
        updated_at: now_iso8601(),
    };
    let mut conn = f.pool.acquire().await.expect("connection");
    let connect = provider_symbols::connect_beside;
    assert!(
        !connect(&mut conn, &mapping(true), MarketDataProvider::Yahoo)
            .await
            .expect("no enabled primary")
    );
    provider_symbols::upsert(&mut *conn, &mapping(false))
        .await
        .expect("disabled while the refresh ran");
    assert!(!connect(&mut conn, &mapping(true), NASDAQ)
        .await
        .expect("existing choice"));
    drop(conn);
    let stored = provider_symbols::find_by_instrument_provider(&f.pool, id, BACKUP)
        .await
        .expect("lookup")
        .expect("mapping");
    assert!(!stored.enabled);
}

#[tokio::test]
async fn only_the_verified_certificate_is_connected_and_a_disabled_backup_stays_off() {
    let f = Fixture::new().await;
    let other = f.holding("JE00BJ7HND00", "TX1").await;
    let id = f.certificate().await;
    f.nasdaq.push_response(Err(silence()));
    f.backup.push_response(Err(silence()));
    f.refresh_on(june(10)).await;
    assert!(
        provider_symbols::find_by_instrument_provider(&f.pool, other, BACKUP)
            .await
            .expect("lookup")
            .is_none()
    );
    let mapping = provider_symbols::find_by_instrument_provider(&f.pool, id, BACKUP)
        .await
        .expect("lookup")
        .expect("connected");
    assert_eq!(mapping.provider_symbol, ISIN);

    let now = now_iso8601();
    provider_symbols::upsert(
        &f.pool,
        &provider_symbols::NewProviderSymbol {
            instrument_id: id,
            provider: BACKUP,
            provider_symbol: ISIN.to_owned(),
            asset_class: None,
            currency: Some("SEK".to_owned()),
            enabled: false,
            created_at: now.clone(),
            updated_at: now,
        },
    )
    .await
    .expect("disable");
    f.nasdaq.push_response(Err(silence()));
    f.refresh_on(june(11)).await;
    assert_eq!(f.backup.calls().len(), 1);
}
