use std::{
    fs,
    future::Future,
    path::Path,
    str::FromStr,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use sqlx::{
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions},
    Sqlite, SqliteConnection, Transaction,
};
use ticker_tape_tally_board_backend::{
    db,
    ledger::LedgerLocation,
    market_data::MarketDataService,
    providers::{FakeFxRateProvider, FakePriceProvider},
    state::AppState,
};

use super::lock_wait::LockWaitSignal;

#[derive(Clone, Copy, Debug)]
pub(super) enum JournalMode {
    Delete,
    Wal,
}

impl JournalMode {
    pub(super) const BOTH: [Self; 2] = [Self::Delete, Self::Wal];
}

pub(super) struct SharedLedgerFile {
    location: LedgerLocation,
    pools: Vec<SqlitePool>,
}

impl SharedLedgerFile {
    pub(super) async fn new(name: &str, mode: JournalMode) -> Self {
        static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
        let unique = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "{name}-{mode:?}-{}-{unique}.sqlite",
            std::process::id()
        ));
        let url = format!("sqlite://{}", path.to_string_lossy().replace('\\', "/"));
        let location = LedgerLocation {
            url,
            path: Some(path),
        };
        let journal_mode = match mode {
            JournalMode::Delete => SqliteJournalMode::Delete,
            JournalMode::Wal => SqliteJournalMode::Wal,
        };
        let seed = SqlitePoolOptions::new()
            .connect_with(
                file_options(&location)
                    .create_if_missing(true)
                    .journal_mode(journal_mode),
            )
            .await
            .expect("create shared test ledger");
        db::migrate(&seed)
            .await
            .expect("migrate shared test ledger");
        seed.close().await;

        Self {
            location,
            pools: Vec::new(),
        }
    }

    pub(super) async fn state_a_with_lock_signal(&mut self) -> (AppState, LockWaitSignal) {
        let signal = LockWaitSignal::default();
        let pool_signal = signal.clone();
        let pool = SqlitePoolOptions::new()
            .after_connect(move |connection, _| {
                let signal = pool_signal.clone();
                Box::pin(async move { signal.install(connection).await })
            })
            .connect_with(file_options(&self.location))
            .await
            .expect("open test ledger with lock-wait signal");
        self.pools.push(pool.clone());
        (state_with_pool(pool), signal)
    }

    pub(super) async fn state_a_with_busy_timeout(&mut self, ms: u64) -> AppState {
        let options = file_options(&self.location).busy_timeout(Duration::from_millis(ms));
        let pool = SqlitePoolOptions::new()
            .connect_with(options)
            .await
            .expect("open test ledger with a short busy timeout");
        self.pools.push(pool.clone());
        state_with_pool(pool)
    }

    pub(super) async fn pool_b(&mut self) -> SqlitePool {
        let opened = db::open(&self.location, db::CreateMissing::No)
            .await
            .expect("open shared test ledger from a second pool");
        self.pools.push(opened.pool.clone());
        opened.pool
    }

    pub(super) async fn close(self) {
        for pool in self.pools {
            pool.close().await;
        }
        let path = self.location.path.expect("file-backed test ledger");
        let sidecars =
            ["sqlite-journal", "sqlite-wal", "sqlite-shm"].map(|ext| path.with_extension(ext));
        for path in std::iter::once(path).chain(sidecars) {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("remove test ledger file {}: {error}", path.display()),
            }
        }
    }
}

fn file_options(location: &LedgerLocation) -> SqliteConnectOptions {
    SqliteConnectOptions::from_str(&location.url)
        .expect("parse test ledger URL")
        .foreign_keys(true)
}

fn state_with_pool(pool: SqlitePool) -> AppState {
    AppState::with_market_data(
        pool,
        MarketDataService::with_providers(FakePriceProvider::new(), FakeFxRateProvider::new()),
    )
}

pub(super) async fn race_state() -> AppState {
    let options = SqliteConnectOptions::from_str("sqlite::memory:")
        .expect("parse in-memory ledger URL")
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(2))
        .connect_with(options)
        .await
        .expect("open one-connection ledger");
    db::migrate(&pool)
        .await
        .expect("migrate one-connection ledger");
    state_with_pool(pool)
}

pub(super) enum LockKind {
    Immediate,
    #[allow(dead_code, reason = "Available for tests that block a pre-write read")]
    Exclusive,
    Read,
}

pub(super) struct HeldWrite(Transaction<'static, Sqlite>);

impl HeldWrite {
    pub(super) async fn begin(pool: &SqlitePool, kind: LockKind) -> Self {
        let tx = match kind {
            LockKind::Immediate => pool.begin_with("BEGIN IMMEDIATE").await,
            LockKind::Exclusive => pool.begin_with("BEGIN EXCLUSIVE").await,
            LockKind::Read => pool.begin().await,
        };
        let mut held = Self(tx.expect("take competing ledger lock"));
        if matches!(kind, LockKind::Read) {
            sqlx::query("SELECT id FROM transactions LIMIT 1")
                .fetch_optional(held.conn())
                .await
                .expect("acquire competing read lock");
        }
        held
    }

    pub(super) fn conn(&mut self) -> &mut SqliteConnection {
        &mut self.0
    }

    pub(super) async fn release(self) {
        self.0
            .commit()
            .await
            .expect("release competing ledger lock");
    }

    pub(super) async fn release_when_waiting_or_answered<T: Send + 'static>(
        self,
        signal: &LockWaitSignal,
        request: impl Future<Output = T> + Send + 'static,
    ) -> T {
        let mut request = tokio::spawn(request);
        let outcome = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::select! {
                _ = signal.waiting() => None,
                answer = &mut request => Some(answer),
            }
        })
        .await;
        let Ok(answer) = outcome else {
            request.abort();
            let _ = request.await;
            panic!("request neither waited for the SQLite lock nor answered within 10 seconds");
        };

        self.release().await;
        match answer {
            Some(answer) => answer,
            None => request.await,
        }
        .expect("ledger request task should complete")
    }
}
