use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};

use crate::{api::ApiError, db::RepoError};

pub mod instruments;
pub mod transactions;

const SQLITE_BUSY: i32 = 5;

pub struct LedgerWrite {
    transaction: Transaction<'static, Sqlite>,
    operation: String,
}

impl LedgerWrite {
    /// Begin an immediate write, identifying the affected row in the operation label.
    pub async fn begin(pool: &SqlitePool, operation: String) -> Result<Self, ApiError> {
        let transaction = pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(|error| map_write_error(error.into(), &operation, "begin"))?;
        Ok(Self {
            transaction,
            operation,
        })
    }

    pub fn conn(&mut self) -> &mut SqliteConnection {
        &mut self.transaction
    }

    pub async fn commit(self) -> Result<(), ApiError> {
        // SQLx rolls back any open transaction on drop, including after a failed commit.
        self.transaction
            .commit()
            .await
            .map_err(|error| map_write_error(error.into(), &self.operation, "commit"))
    }

    async fn rollback(self) -> Result<(), sqlx::Error> {
        self.transaction.rollback().await
    }
}

/// Map errors from request reads that occur before the write has begun.
pub fn refuse_busy_before_write(error: RepoError, operation: &str) -> ApiError {
    map_write_error(error, operation, "before write")
}

fn map_write_error(error: RepoError, operation: &str, step: &str) -> ApiError {
    let RepoError::Sqlx(sqlx::Error::Database(database_error)) = &error else {
        return error.into();
    };
    let code = database_error
        .code()
        .and_then(|code| code.parse::<i32>().ok());
    // The primary SQLite result code is the low byte of an extended result code.
    if code.is_some_and(|code| code & 0xff == SQLITE_BUSY) {
        crate::engine_warn!("{operation}: ledger busy at {step}");
        ApiError::ledger_busy()
    } else {
        error.into()
    }
}
