use super::*;
use crate::providers::PriceProvider;
use rust_decimal_macros::dec;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ISIN: &str = "JE00BJ7HNC92";

fn day(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 6, day).expect("date")
}

fn request() -> PriceHistoryRequest {
    PriceHistoryRequest {
        symbol: ISIN.to_owned(),
        asset_class: None,
        quote_currency: Some("SEK".to_owned()),
        start: day(1),
        end: day(12),
    }
}

fn page(isin: &str, currency: &str) -> String {
    format!(
        "<table><span data-i18n-key=\"UnitedGrid:Isin\">ISIN</span>\n<span \t\tdata-prop=\"Isin\" \n>{isin}</span>\n<span data-prop=\"CurrencyIsoCode\" \n>{currency}</span></table>"
    )
}

fn chart(suffix: &str, quotes: &[(&str, &str)]) -> String {
    let data = quotes
        .iter()
        .map(|(time, value)| {
            let millis = DateTime::parse_from_rfc3339(time)
                .expect("time")
                .timestamp_millis();
            format!("[{millis},{value}]")
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"FriendlyId\":null,\"Diagrams\":[{{\"Name\":\"Product\",\"Data\":[{data}],\"ValueSuffix\":\"{suffix}\"}}],\"IsNormalized\":false}}"
    )
}

fn daily() -> String {
    chart(
        "SEK",
        &[
            ("2026-06-10T15:25:00Z", "101.5"),
            ("2026-06-11T15:25:01Z", "102"),
        ],
    )
}

fn intraday() -> String {
    chart(
        "SEK",
        &[
            ("2026-06-11T15:15:00Z", "101.9"),
            ("2026-06-12T07:00:00Z", "103"),
            ("2026-06-12T09:15:00Z", "104.25"),
        ],
    )
}

fn values(rows: &[DailyClose]) -> Vec<(NaiveDate, Decimal)> {
    rows.iter().map(|row| (row.date, row.close)).collect()
}

/// Answers each request with the next body and records what was asked.
async fn server(answers: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        for (status, body) in answers {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut head = Vec::new();
            let mut buffer = [0u8; 1024];
            while !head.windows(4).any(|end| end == b"\r\n\r\n") {
                let read = socket.read(&mut buffer).await.expect("read");
                assert!(read > 0, "request ended early");
                head.extend_from_slice(&buffer[..read]);
            }
            log.lock()
                .expect("log")
                .push(String::from_utf8_lossy(&head).into_owned());
            let answer = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(answer.as_bytes()).await.expect("write");
        }
    });
    (url, seen)
}

#[tokio::test]
async fn checks_the_page_then_reads_both_series_under_the_apps_own_name() {
    let (url, seen) = server(vec![
        (200, page(ISIN, "SEK")),
        (200, daily()),
        (200, intraday()),
    ])
    .await;
    let history = MorganStanleyClient::with_base_url(url)
        .daily_history(&request())
        .await
        .expect("history");

    assert_eq!(
        values(&history.closes),
        [
            (day(10), dec!(101.5)),
            (day(11), dec!(102)),
            (day(12), dec!(104.25))
        ]
    );
    assert!(history.closes.iter().all(|row| row.currency == "SEK"
        && row.provider == PROVIDER
        && row.provider_symbol == ISIN));
    let seen = seen.lock().expect("log");
    assert!(seen[0].starts_with("GET /se/en/alphabeta-trackers/product-details/je00bj7hnc92 "));
    assert!(seen[1].starts_with(
        "GET /SE/en-GB/UnitedChart/ProductChartData?friendlyId=JE00BJ7HNC92&period=OneYear "
    ));
    assert!(seen[2].contains("period=OneMonth "));
    let own_name = concat!(
        "user-agent: ",
        env!("CARGO_PKG_NAME"),
        "/",
        env!("CARGO_PKG_VERSION"),
        "\r\n"
    );
    assert!(seen
        .iter()
        .all(|head| head.to_ascii_lowercase().contains(own_name)));
}

#[tokio::test]
async fn another_product_or_currency_is_refused_before_any_price_is_requested() {
    for wrong in [
        page("JE00BJ7HND00", "SEK"),
        page(ISIN, "EUR"),
        page(ISIN, "SEK") + &page("JE00BJ7HND00", "SEK"),
        "<html>maintenance</html>".to_owned(),
    ] {
        let (url, seen) = server(vec![(200, wrong), (200, daily()), (200, intraday())]).await;
        let error = MorganStanleyClient::with_base_url(url)
            .daily_history(&request())
            .await
            .expect_err("wrong page");
        assert_eq!(error.reason(), ProviderMissingReason::ProviderError);
        assert_eq!(seen.lock().expect("log").len(), 1);
    }
}

#[tokio::test]
async fn a_refusal_or_a_failed_second_series_yields_no_prices() {
    for answers in [
        vec![(403, String::new())],
        vec![(200, page(ISIN, "SEK")), (429, String::new())],
        vec![
            (200, page(ISIN, "SEK")),
            (200, daily()),
            (503, String::new()),
        ],
    ] {
        let status = answers.last().expect("answer").0;
        let (url, _) = server(answers).await;
        let error = MorganStanleyClient::with_base_url(url)
            .daily_history(&request())
            .await
            .expect_err("refused");
        assert_eq!(error.status(), Some(status));
    }
}

#[test]
fn a_changed_chart_is_refused_as_a_whole() {
    let good = daily();
    for bad in [
        "<html></html>".to_owned(),
        r#"{"Diagrams":[],"IsNormalized":false}"#.to_owned(),
        chart("%", &[("2026-06-10T15:25:00Z", "101.5")]),
        chart("USD", &[("2026-06-10T15:25:00Z", "101.5")]),
        chart("SEK", &[("2026-06-10T15:25:00Z", "0")]),
        chart("SEK", &[("2026-06-10T15:25:00Z", "null")]),
        good.replace("\"IsNormalized\":false", "\"IsNormalized\":true"),
    ] {
        for (daily, intraday) in [(&bad, &good), (&good, &bad)] {
            let error = closes(&request(), "SEK", daily, intraday).expect_err("changed chart");
            assert_eq!(
                error.reason(),
                ProviderMissingReason::ProviderError,
                "{bad}"
            );
        }
    }
}

#[test]
fn an_intraday_chart_of_another_product_or_scale_is_refused() {
    for quotes in [
        // A hundred times the daily chart's price, on both days.
        vec![
            ("2026-06-11T15:15:00Z", "10200"),
            ("2026-06-12T09:15:00Z", "10300"),
        ],
        // No day in common.
        vec![("2026-06-12T09:15:00Z", "103")],
        vec![],
    ] {
        let error = closes(&request(), "SEK", &daily(), &chart("SEK", &quotes))
            .expect_err("another product");
        assert_eq!(error.reason(), ProviderMissingReason::ProviderError);
    }
}

#[test]
fn holiday_repeats_weekends_and_days_outside_the_range_are_left_out() {
    let daily = chart(
        "SEK",
        &[
            ("2026-05-29T15:25:00Z", "90"),
            ("2026-06-05T05:57:00Z", "95"),
            ("2026-06-06T15:25:00Z", "96"),
            ("2026-06-10T10:55:00Z", "101.5"),
            ("2026-06-10T20:00:00Z", "150"),
        ],
    );
    let intraday = chart(
        "SEK",
        &[
            ("2026-06-10T10:45:00Z", "101.5"),
            ("2026-06-15T10:00:00Z", "110"),
        ],
    );
    let rows = closes(&request(), "SEK", &daily, &intraday).expect("rows");
    assert_eq!(values(&rows), [(day(10), dec!(101.5))]);

    let winter_repeat = DateTime::parse_from_rfc3339("2026-12-31T06:57:00Z")
        .expect("time")
        .to_utc();
    assert!(!in_trading_hours(winter_repeat));

    let empty = chart("SEK", &[]);
    let error = closes(&request(), "SEK", &empty, &empty).expect_err("nothing");
    assert_eq!(error.reason(), ProviderMissingReason::NoDataInRange);
}
