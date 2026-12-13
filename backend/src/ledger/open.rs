use crate::{
    config::{AppConfig, BackupDirectory},
    db::{self, CreateMissing},
    ledger::{
        plan_retention, take_snapshot, BackupError, LaunchBackupOutcome, RetentionPolicy,
        SnapshotFile, SnapshotKind,
    },
    startup_error::StartupError,
};

#[derive(Debug)]
pub struct OpenedLedgerWithBackup {
    pub pool: sqlx::sqlite::SqlitePool,
    pub created_now: bool,
    pub launch_backup: LaunchBackupOutcome,
}

pub async fn open(config: &AppConfig) -> Result<OpenedLedgerWithBackup, StartupError> {
    if config.backup_dir == BackupDirectory::DatabaseOverrideNeedsBackupDirectory {
        crate::engine_warn!(
            "backups disabled for this launch of ledger {}: {}",
            config.ledger.url,
            config.backup_dir.display()
        );
    }
    let create = if config.create_ledger_if_missing {
        CreateMissing::Yes
    } else {
        CreateMissing::No
    };
    let opened = db::open(&config.ledger, create)
        .await
        .map_err(|source| StartupError::ledger_open(&config.ledger, config.mode, source))?;
    let pending = db::pending_migrations(&opened.pool)
        .await
        .map_err(|source| StartupError::MigrationFailed {
            path: config.ledger.path.clone(),
            source: Box::new(source),
        })?;
    if pending > 0 && !opened.created_now {
        let directory = match resolved_backup_directory(config) {
            Ok(directory) => directory,
            Err(error) => {
                opened.pool.close().await;
                return Err(error);
            }
        };
        let path = ledger_path(config)?.to_path_buf();
        if let Err(error) =
            take_snapshot(&opened.pool, &path, directory, SnapshotKind::PreMigration).await
        {
            opened.pool.close().await;
            return Err(StartupError::PreMigrationBackupFailed(error));
        }
    }
    db::migrate(&opened.pool)
        .await
        .map_err(|source| StartupError::MigrationFailed {
            path: config.ledger.path.clone(),
            source: Box::new(source),
        })?;
    let launch_backup = if config.backup_enabled {
        match config.backup_dir.path() {
            Some(directory) => match take_snapshot(
                &opened.pool,
                ledger_path(config)?,
                directory,
                SnapshotKind::Launch,
            )
            .await
            {
                Ok(_) => LaunchBackupOutcome::succeeded(),
                Err(error) => {
                    crate::engine_error!("launch snapshot failed: {error}");
                    LaunchBackupOutcome::failed(error)
                }
            },
            None => {
                let error = format!("resolve backup directory: {}", config.backup_dir.display());
                crate::engine_error!(
                    "launch snapshot failed for ledger {} in {} with snapshot path unavailable during resolve backup directory: {}",
                    ledger_path(config).expect("file-backed ledger").display(),
                    config.backup_dir.display(),
                    error
                );
                LaunchBackupOutcome::failed(error)
            }
        }
    } else {
        LaunchBackupOutcome::disabled()
    };
    if let Some(directory) = config.backup_dir.path() {
        prune(ledger_path(config).expect("file-backed ledger"), directory);
    }
    Ok(OpenedLedgerWithBackup {
        pool: opened.pool,
        created_now: opened.created_now,
        launch_backup,
    })
}

fn ledger_path(config: &AppConfig) -> Result<&std::path::Path, StartupError> {
    config
        .ledger
        .path
        .as_deref()
        .ok_or_else(|| StartupError::LedgerMustBeFileBacked {
            url: config.ledger.url.clone(),
            mode: config.mode,
        })
}

fn resolved_backup_directory(config: &AppConfig) -> Result<&std::path::Path, StartupError> {
    config.backup_dir.path().ok_or_else(|| {
        StartupError::PreMigrationBackupFailed(Box::new(BackupError {
            ledger_path: config.ledger.path.clone().unwrap_or_default(),
            backup_directory: config.backup_dir.display().into(),
            snapshot_path: None,
            operation: "resolve backup directory",
            source: config.backup_dir.display(),
        }))
    })
}

fn prune(ledger_path: &std::path::Path, directory: &std::path::Path) {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            crate::engine_error!(
                "backup prune failed for ledger {} in {} with snapshot path unavailable during list backup directory: {error}",
                ledger_path.display(),
                directory.display(),
            );
            return;
        }
    };
    let files: Vec<_> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| SnapshotFile::parse(&entry.path()))
        .collect();
    for file in plan_retention(&files, crate::clock::now_utc(), &RetentionPolicy::default()).delete
    {
        if let Err(error) = std::fs::remove_file(&file) {
            crate::engine_error!(
                "backup prune failed for ledger {} in {} for snapshot {} during remove retained snapshot: {error}",
                ledger_path.display(),
                directory.display(),
                file.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        fs,
        net::{IpAddr, Ipv4Addr},
        time::{SystemTime, UNIX_EPOCH},
    };

    use crate::{
        config::{
            tests::TestEnv, AppConfig, Mode, CREATE_LEDGER_IF_MISSING_ENV, DATABASE_URL_ENV,
            MODE_ENV,
        },
        ledger::{
            plan_retention, resolve, retention::snapshot_file_name, LaunchBackupStatus,
            RetentionPolicy, SnapshotFile, SnapshotKind,
        },
    };

    #[tokio::test]
    async fn overridden_ledger_leaves_production_backup_folder_untouched() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = crate::test_support::workspace_target_path("test-ledger-open")
            .join(format!("backup-isolation-{unique}"));
        let onedrive = root.join("sync");
        let backups = onedrive.join("TickerTapeTallyBoard").join("Backups");
        fs::create_dir_all(&backups).expect("synthetic production backup folder");
        let now = crate::clock::now_utc();
        let mut expected = BTreeMap::new();
        for day in 1..=12 {
            let timestamp = now - chrono::Duration::days(day * 40);
            let name = snapshot_file_name(timestamp, SnapshotKind::Launch, 1);
            let bytes = format!("synthetic snapshot {day}").into_bytes();
            fs::write(backups.join(&name), &bytes).expect("write synthetic snapshot");
            expected.insert(std::ffi::OsString::from(name), bytes);
        }
        let snapshots: Vec<_> = expected
            .keys()
            .map(|name| SnapshotFile::parse(&backups.join(name)).expect("snapshot name"))
            .collect();
        assert!(
            !plan_retention(&snapshots, now, &RetentionPolicy::default())
                .delete
                .is_empty(),
            "synthetic snapshots must include files eligible for pruning"
        );

        let database_url = format!(
            "sqlite://{}",
            root.join("scratch.sqlite")
                .to_string_lossy()
                .replace('\\', "/")
        );
        let app_data = root.join("local-data");
        let config = {
            let _guard = TestEnv::new(&[
                (MODE_ENV, Some("production")),
                (DATABASE_URL_ENV, Some(&database_url)),
                (CREATE_LEDGER_IF_MISSING_ENV, Some("true")),
                ("LOCALAPPDATA", app_data.to_str()),
                ("OneDrive", onedrive.to_str()),
            ]);
            AppConfig::from_env().expect("scratch ledger config")
        };
        let opened = super::open(&config)
            .await
            .expect("scratch ledger must open");
        opened.pool.close().await;
        let actual: BTreeMap<_, _> = fs::read_dir(&backups)
            .expect("list production backup folder")
            .map(|entry| {
                let entry = entry.expect("backup folder entry");
                (
                    entry.file_name(),
                    fs::read(entry.path()).expect("backup file bytes"),
                )
            })
            .collect();
        fs::remove_dir_all(root).expect("remove test directory");

        assert_eq!(actual, expected, "production backup folder untouched");
        assert_eq!(opened.launch_backup.status, LaunchBackupStatus::Failed);
    }

    #[tokio::test]
    async fn creates_and_migrates_when_creation_is_explicit() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let directory = crate::test_support::workspace_target_path("test-ledger-open")
            .join(format!("created-{unique}"));
        fs::create_dir_all(&directory).expect("test directory");
        let path = directory.join("ledger.sqlite");
        let config = AppConfig {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8480,
            ledger: resolve(
                &format!("sqlite://{}", path.to_string_lossy().replace('\\', "/")),
                Mode::Production,
            )
            .expect("location"),
            static_assets_dir: directory.clone(),
            mode: Mode::Production,
            create_ledger_if_missing: true,
            backup_enabled: false,
            backup_dir: crate::config::BackupDirectory::Resolved(directory.join("backups")),
            log_file: crate::config::LogFile::Unresolved("test".to_owned()),
            log_max_bytes: crate::engine_logging::DEFAULT_MAX_BYTES,
            market_data_refresh_enabled: false,
            launch_refresh_enabled: false,
        };

        let opened = super::open(&config).await.expect("ledger should open");
        assert!(opened.created_now);
        assert_eq!(
            crate::db::pending_migrations(&opened.pool)
                .await
                .expect("migration status"),
            0
        );
        assert!(!directory.join("backups").exists());
        opened.pool.close().await;
        fs::remove_dir_all(directory).expect("remove test directory");
    }

    #[tokio::test]
    async fn pre_migration_snapshot_is_mandatory_even_when_launch_backups_are_disabled() {
        let directory =
            crate::test_support::workspace_target_path("test-ledger-open").join(format!(
                "pending-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("ledger.sqlite");
        let location = resolve(
            &format!("sqlite://{}", path.to_string_lossy().replace('\\', "/")),
            Mode::Production,
        )
        .unwrap();
        let first = crate::db::open(&location, crate::db::CreateMissing::Yes)
            .await
            .unwrap();
        first.pool.close().await;
        let config = AppConfig {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8480,
            ledger: location,
            static_assets_dir: directory.clone(),
            mode: Mode::Production,
            create_ledger_if_missing: false,
            backup_enabled: false,
            backup_dir: crate::config::BackupDirectory::Resolved(directory.join("backups")),
            log_file: crate::config::LogFile::Unresolved("test".to_owned()),
            log_max_bytes: crate::engine_logging::DEFAULT_MAX_BYTES,
            market_data_refresh_enabled: false,
            launch_refresh_enabled: false,
        };
        let opened = super::open(&config).await.unwrap();
        assert_eq!(
            opened.launch_backup.status,
            crate::ledger::LaunchBackupStatus::Disabled
        );
        assert!(fs::read_dir(directory.join("backups"))
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("premigration")));
        opened.pool.close().await;
        fs::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn unresolved_directory_blocks_pending_migration_but_not_launch() {
        let directory =
            crate::test_support::workspace_target_path("test-ledger-open").join(format!(
                "unresolved-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("ledger.sqlite");
        let location = resolve(
            &format!("sqlite://{}", path.to_string_lossy().replace('\\', "/")),
            Mode::Production,
        )
        .unwrap();
        let first = crate::db::open(&location, crate::db::CreateMissing::Yes)
            .await
            .unwrap();
        first.pool.close().await;
        let config = AppConfig {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8480,
            ledger: location,
            static_assets_dir: directory.clone(),
            mode: Mode::Production,
            create_ledger_if_missing: false,
            backup_enabled: true,
            backup_dir: crate::config::BackupDirectory::Unresolved(
                "OneDrive is not set".to_owned(),
            ),
            log_file: crate::config::LogFile::Unresolved("test".to_owned()),
            log_max_bytes: crate::engine_logging::DEFAULT_MAX_BYTES,
            market_data_refresh_enabled: false,
            launch_refresh_enabled: false,
        };
        let error = super::open(&config)
            .await
            .expect_err("pending migration must require a backup directory");
        assert!(matches!(
            error,
            crate::startup_error::StartupError::PreMigrationBackupFailed(..)
        ));
        fs::remove_dir_all(directory).unwrap();
    }

    #[tokio::test]
    async fn unresolved_directory_is_a_nonfatal_failed_launch_after_migration() {
        let directory =
            crate::test_support::workspace_target_path("test-ledger-open").join(format!(
                "launch-failure-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("ledger.sqlite");
        let location = resolve(
            &format!("sqlite://{}", path.to_string_lossy().replace('\\', "/")),
            Mode::Production,
        )
        .unwrap();
        let first = crate::db::open(&location, crate::db::CreateMissing::Yes)
            .await
            .unwrap();
        crate::db::migrate(&first.pool).await.unwrap();
        first.pool.close().await;
        let config = AppConfig {
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8480,
            ledger: location,
            static_assets_dir: directory.clone(),
            mode: Mode::Production,
            create_ledger_if_missing: false,
            backup_enabled: true,
            backup_dir: crate::config::BackupDirectory::Unresolved(
                "OneDrive is not set".to_owned(),
            ),
            log_file: crate::config::LogFile::Unresolved("test".to_owned()),
            log_max_bytes: crate::engine_logging::DEFAULT_MAX_BYTES,
            market_data_refresh_enabled: false,
            launch_refresh_enabled: false,
        };
        let opened = super::open(&config).await.unwrap();
        assert_eq!(
            opened.launch_backup.status,
            crate::ledger::LaunchBackupStatus::Failed
        );
        assert!(opened.launch_backup.error.is_some());
        opened.pool.close().await;
        fs::remove_dir_all(directory).unwrap();
    }
}
