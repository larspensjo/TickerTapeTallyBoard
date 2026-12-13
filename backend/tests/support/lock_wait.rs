use std::{
    ffi::{c_int, c_void},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use libsqlite3_sys::{sqlite3_busy_handler, SQLITE_OK};
use sqlx::SqliteConnection;
use tokio::sync::Notify;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const BUSY_POLL_INTERVAL: Duration = Duration::from_millis(1);

#[derive(Clone, Default)]
pub(super) struct LockWaitSignal(Arc<Notify>);

impl LockWaitSignal {
    pub(super) async fn install(
        &self,
        connection: &mut SqliteConnection,
    ) -> Result<(), sqlx::Error> {
        let mut handle = connection.lock_handle().await?;
        let handler = Arc::new(BusyHandler {
            signal: self.clone(),
            deadline: Mutex::new(Instant::now()),
        });
        let context = Arc::as_ptr(&handler).cast_mut().cast::<c_void>();

        // SQLite owns the collation closure until it closes this connection.
        // The closure keeps the busy handler's context alive for that lifetime.
        handle.create_collation("test_busy_handler_context", move |left, right| {
            let _context_owner = &handler;
            left.cmp(right)
        })?;

        // SAFETY: the locked handle excludes SQLx's worker during registration.
        // The connection's collation owns the callback context until close.
        let code = unsafe {
            sqlite3_busy_handler(
                handle.as_raw_handle().as_ptr(),
                Some(wait_for_lock),
                context,
            )
        };
        if code != SQLITE_OK {
            return Err(sqlx::Error::Protocol(format!(
                "installing the SQLite busy handler failed with result code {code}"
            )));
        }
        Ok(())
    }

    pub(super) async fn waiting(&self) {
        self.0.notified().await;
    }
}

struct BusyHandler {
    signal: LockWaitSignal,
    deadline: Mutex<Instant>,
}

unsafe extern "C" fn wait_for_lock(context: *mut c_void, previous_calls: c_int) -> c_int {
    // SAFETY: SQLite passes back the pointer registered by install. The
    // connection still owns the Arc, and the callback only borrows its contents.
    let handler = unsafe { &*context.cast::<BusyHandler>() };
    let now = Instant::now();
    let deadline = {
        let mut deadline = handler
            .deadline
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if previous_calls == 0 {
            *deadline = now + BUSY_TIMEOUT;
            handler.signal.0.notify_one();
        }
        *deadline
    };

    let remaining = deadline.saturating_duration_since(now);
    if remaining.is_zero() {
        return 0;
    }
    thread::sleep(BUSY_POLL_INTERVAL.min(remaining));
    c_int::from(Instant::now() < deadline)
}
