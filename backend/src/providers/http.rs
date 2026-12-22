use reqwest::Client;
use std::time::Duration;

pub(crate) fn build_client() -> Client {
    build_client_with_timeout(Duration::from_secs(20))
}

pub(crate) fn build_client_with_timeout(timeout: Duration) -> Client {
    Client::builder()
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!(
            env!("CARGO_PKG_NAME"),
            "/",
            env!("CARGO_PKG_VERSION")
        ))
        .build()
        .expect("provider HTTP client should build")
}
