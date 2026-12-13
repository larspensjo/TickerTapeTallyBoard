use std::{fmt, fs, path::PathBuf, str::FromStr, time::Duration};

use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions},
    Row,
};

use crate::ledger::LedgerLocation;

pub(crate) const LEDGER_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateMissing {
    Yes,
    No,
}

pub struct OpenedLedger {
    pub pool: SqlitePool,
    pub created_now: bool,
}

#[derive(Debug)]
pub enum OpenError {
    Missing { path: PathBuf },
    NotFileBacked,
    Sqlx(sqlx::Error),
}

impl fmt::Display for OpenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { path } => {
                write!(formatter, "ledger does not exist: {}", path.display())
            }
            Self::NotFileBacked => write!(formatter, "ledger location is not file-backed"),
            Self::Sqlx(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<sqlx::Error> for OpenError {
    fn from(error: sqlx::Error) -> Self {
        Self::Sqlx(error)
    }
}

pub async fn open(
    location: &LedgerLocation,
    create: CreateMissing,
) -> Result<OpenedLedger, OpenError> {
    open_with_busy_timeout(location, create, LEDGER_BUSY_TIMEOUT).await
}

pub async fn open_with_busy_timeout(
    location: &LedgerLocation,
    create: CreateMissing,
    busy_timeout: Duration,
) -> Result<OpenedLedger, OpenError> {
    let path = location.path.as_ref().ok_or(OpenError::NotFileBacked)?;
    let existed = path.exists();

    if !existed && matches!(create, CreateMissing::No) {
        return Err(OpenError::Missing { path: path.clone() });
    }

    if !existed && matches!(create, CreateMissing::Yes) {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|error| OpenError::Sqlx(sqlx::Error::Io(error)))?;
            }
        }
    }

    let options = SqliteConnectOptions::from_str(&location.url)?
        .create_if_missing(matches!(create, CreateMissing::Yes))
        .foreign_keys(true)
        .busy_timeout(busy_timeout);
    let pool = SqlitePoolOptions::new().connect_with(options).await?;
    let mode = journal_mode(&pool).await?;
    crate::engine_info!(
        "opened ledger {} (journal mode: {mode}, busy timeout: {busy_timeout:?})",
        path.display()
    );

    Ok(OpenedLedger {
        pool,
        created_now: !existed,
    })
}

pub async fn journal_mode(pool: &SqlitePool) -> Result<String, sqlx::Error> {
    sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(pool)
        .await
}

pub async fn pending_migrations(pool: &SqlitePool) -> Result<usize, sqlx::Error> {
    let applied = match sqlx::query("SELECT version FROM _sqlx_migrations WHERE success = 1")
        .fetch_all(pool)
        .await
    {
        Ok(rows) => rows
            .into_iter()
            .map(|row| row.get::<i64, _>("version"))
            .collect::<Vec<_>>(),
        Err(sqlx::Error::Database(error)) if error.message().contains("no such table") => {
            Vec::new()
        }
        Err(error) => return Err(error),
    };
    Ok(sqlx::migrate!("./migrations")
        .iter()
        .filter(|migration| !applied.contains(&migration.version))
        .count())
}

pub async fn migrate(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::migrate!("./migrations")
        .run(pool)
        .await
        .map_err(|error| sqlx::Error::Configuration(Box::new(error)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Mode, ledger::resolve};
    use futures::FutureExt;
    use sqlx::sqlite::SqliteJournalMode;
    use std::{
        fs,
        panic::{resume_unwind, AssertUnwindSafe},
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    };

    fn test_db_path(name: &str) -> PathBuf {
        test_db_path_in(name, crate::test_support::workspace_target_path("test-dbs"))
    }

    fn test_db_path_in(name: &str, directory: PathBuf) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time should be after UNIX_EPOCH")
            .as_nanos();
        fs::create_dir_all(&directory).expect("test database directory should be created");
        directory.join(format!("{name}-{unique}.sqlite"))
    }

    fn ledger_connection_test_path(name: &str) -> PathBuf {
        // Cargo exports CARGO_TARGET_TMPDIR to integration tests. Library tests
        // use the same scratch directory under this workspace's target directory.
        test_db_path_in(name, crate::test_support::workspace_target_path("tmp"))
    }

    fn location_for(path: &Path) -> LedgerLocation {
        resolve(
            &format!("sqlite://{}", path.to_string_lossy().replace('\\', "/")),
            Mode::Production,
        )
        .expect("test ledger location should resolve")
    }

    #[tokio::test]
    async fn ledger_connections_wait_five_seconds_for_the_write_lock() {
        let path = ledger_connection_test_path("ledger-busy-timeout");
        let opened = open(&location_for(&path), CreateMissing::Yes)
            .await
            .expect("open temporary ledger");
        let busy_timeout: i64 = sqlx::query_scalar("PRAGMA busy_timeout")
            .fetch_one(&opened.pool)
            .await
            .expect("read busy timeout");
        opened.pool.close().await;
        cleanup_sqlite_files(&path);

        assert_eq!(
            (busy_timeout,),
            (5000,),
            "ledger connections wait 5000 ms for the write lock"
        );
    }

    #[tokio::test]
    async fn opening_a_ledger_keeps_and_reports_its_journal_mode() {
        for (mode, expected) in [
            (SqliteJournalMode::Delete, "delete"),
            (SqliteJournalMode::Wal, "wal"),
        ] {
            let path = ledger_connection_test_path(expected);
            let location = location_for(&path);
            let options = SqliteConnectOptions::from_str(&location.url).expect("ledger options");
            let seed = SqlitePoolOptions::new()
                .connect_with(options.clone().create_if_missing(true).journal_mode(mode))
                .await
                .expect("create temporary ledger with its journal mode");
            migrate(&seed).await.expect("migrate temporary ledger");
            seed.close().await;

            let opened = open(&location, CreateMissing::No)
                .await
                .expect("open existing temporary ledger");
            let independent_pool = SqlitePoolOptions::new()
                .connect_with(options)
                .await
                .expect("open an independent connection to read the file journal mode");
            let file_mode: String = sqlx::query_scalar("PRAGMA journal_mode")
                .fetch_one(&independent_pool)
                .await
                .expect("read the file journal mode");
            independent_pool.close().await;

            let reported_mode = AssertUnwindSafe(journal_mode(&opened.pool))
                .catch_unwind()
                .await;
            opened.pool.close().await;
            cleanup_sqlite_files(&path);
            let reported_mode = reported_mode
                .unwrap_or_else(|panic| resume_unwind(panic))
                .unwrap_or_else(|error| error.to_string());

            assert_eq!(
                (reported_mode.as_str(), file_mode.as_str()),
                (expected, expected),
                "opening a ledger keeps and reports its journal mode"
            );
        }
    }

    #[tokio::test]
    async fn no_create_leaves_missing_path_untouched() {
        let path = test_db_path("missing");
        let result = open(&location_for(&path), CreateMissing::No).await;

        assert!(matches!(result, Err(OpenError::Missing { .. })));
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn open_creates_file_reports_pending_migrations_and_enables_foreign_keys() {
        let path = test_db_path("created");
        let location = location_for(&path);

        let opened = open(&location, CreateMissing::Yes)
            .await
            .expect("file database should open");

        assert!(opened.created_now);

        let foreign_keys_enabled: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&opened.pool)
            .await
            .expect("foreign key pragma should be readable");
        assert_eq!(foreign_keys_enabled, 1);

        opened.pool.close().await;

        let opened = open(&location, CreateMissing::No)
            .await
            .expect("existing database should open");
        assert!(!opened.created_now);
        assert_eq!(
            pending_migrations(&opened.pool)
                .await
                .expect("pending migrations should be reported"),
            sqlx::migrate!("./migrations").iter().count()
        );

        migrate(&opened.pool)
            .await
            .expect("migrations should succeed");
        assert_eq!(
            pending_migrations(&opened.pool)
                .await
                .expect("migration status should be reported"),
            0
        );
        opened.pool.close().await;

        assert!(path.is_file());
        cleanup_sqlite_files(&path);
    }

    #[tokio::test]
    async fn create_missing_creates_parent_directories() {
        let path = test_db_path("missing-parent-root")
            .with_extension("")
            .join("nested")
            .join("created.sqlite");
        let parent = path.parent().expect("ledger should have a parent");
        assert!(!parent.exists());

        let opened = open(&location_for(&path), CreateMissing::Yes)
            .await
            .expect("file database and parents should be created");

        assert!(opened.created_now);
        assert!(path.is_file());
        opened.pool.close().await;
        cleanup_sqlite_files(&path);
        fs::remove_dir_all(
            path.parent()
                .and_then(Path::parent)
                .expect("test root should exist"),
        )
        .expect("test directories should be removed");
    }

    #[tokio::test]
    async fn ledger_with_refresh_claim_migration_gains_a_ledger_id_and_keeps_its_counter() {
        // Migration 8 was applied to a production ledger in this exact form;
        // its bytes must never change again.
        let migrator = sqlx::migrate!("./migrations");
        let refresh_claim = migrator
            .iter()
            .find(|migration| migration.version == 8)
            .expect("refresh claim migration should exist");
        let checksum: String = refresh_claim
            .checksum
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            checksum,
            "15cb0cfe2f2e012d7e3a95296e8b328b3c89a3e633f1eae7114a3e4455f4d0c6\
             5e093a0a54edfd9a49dfac01c4d82b93"
        );

        let path = test_db_path("refresh-claim-upgrade");
        let opened = open(&location_for(&path), CreateMissing::Yes)
            .await
            .expect("file database should open");
        migrator
            .run_to(8, &opened.pool)
            .await
            .expect("migrations through the refresh claim should apply");
        sqlx::query("UPDATE data_revision SET counter = 3 WHERE id = 1")
            .execute(&opened.pool)
            .await
            .expect("counter should be writable");

        migrate(&opened.pool)
            .await
            .expect("remaining migrations should apply");

        let (ledger_id, counter): (String, i64) =
            sqlx::query_as("SELECT ledger_id, counter FROM data_revision WHERE id = 1")
                .fetch_one(&opened.pool)
                .await
                .expect("data revision row should exist");
        assert_eq!(counter, 3);
        assert_eq!(ledger_id.len(), 32);
        assert!(ledger_id.chars().all(|c| c.is_ascii_hexdigit()));

        opened.pool.close().await;
        cleanup_sqlite_files(&path);
    }

    #[tokio::test]
    async fn memory_location_returns_typed_error() {
        let result = open(&crate::ledger::memory(), CreateMissing::Yes).await;

        assert!(matches!(result, Err(OpenError::NotFileBacked)));
    }

    fn cleanup_sqlite_files(db_path: &Path) {
        for path in [
            db_path.to_path_buf(),
            db_path.with_extension("sqlite-journal"),
            db_path.with_extension("sqlite-shm"),
            db_path.with_extension("sqlite-wal"),
        ] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("failed to remove {}: {error}", path.display()),
            }
        }
    }
}
