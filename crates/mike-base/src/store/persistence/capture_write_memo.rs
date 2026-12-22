//! The newest captured request's `created_at`, kept in memory. `/api/health`
//! reads it on every call (proxy-forward probes health about once a second),
//! so it is read from `requests.requests` only until a value is known; after
//! that each request this process commits moves it forward.
//!
//! Once known, it counts only this process's captures, which is what the
//! capture-stall check means: requests reached this proxy but none was written.
//! Another machine writing to the shared database no longer hides a stall here.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};

#[cfg(any(test, feature = "test-seams"))]
use super::capture_retry::{self, WriteFailure};
use super::{PersistError, PersistHandle};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureWriteCounts {
    pub saved: u64,
    pub failed: u64,
}

impl CaptureWriteCounts {
    pub fn show_captures_saved(self) -> bool {
        self.saved > 0 && self.failed == 0
    }
}

#[derive(Default)]
struct CaptureWriteOutcomes {
    saved: AtomicU64,
    failed: AtomicU64,
}

#[derive(Default)]
struct CaptureHolds(Mutex<HoldState>);

#[derive(Default)]
struct HoldState {
    newest: Option<DateTime<Utc>>,
    write_failed: bool,
}

#[derive(Default)]
struct LatestCaptureWrite(Mutex<Option<DateTime<Utc>>>);

impl LatestCaptureWrite {
    fn get(&self) -> Option<DateTime<Utc>> {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn advance(&self, at: DateTime<Utc>) {
        let mut kept = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.is_none_or(|current| current < at) {
            *kept = Some(at);
        }
    }
}

impl PersistHandle {
    /// Records that a request created at `at` was committed to `requests.requests`.
    pub fn note_capture_write(&self, at: DateTime<Utc>) {
        self.memo::<LatestCaptureWrite>().advance(at);
        self.with_capture_holds(|holds| holds.write_failed = false);
    }

    fn with_capture_holds<T>(&self, f: impl FnOnce(&mut HoldState) -> T) -> T {
        let holds = self.memo::<CaptureHolds>();
        let mut state = holds
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut state)
    }

    /// Records that a request created at `at` finished and is kept in memory on purpose,
    /// until its dispatch or placement is known.
    pub fn note_capture_held(&self, at: DateTime<Utc>) {
        self.with_capture_holds(|holds| holds.newest = holds.newest.max(Some(at)));
    }

    pub fn note_capture_write_failed(&self) {
        self.with_capture_holds(|holds| holds.write_failed = true);
    }

    /// The newest request held on purpose. `None` after a failed write, until a write
    /// succeeds, so holds never hide a write path that is really stalled.
    pub fn latest_capture_held_at(&self) -> Option<DateTime<Utc>> {
        self.with_capture_holds(|holds| holds.newest.filter(|_| !holds.write_failed))
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn note_capture_write_outcome<T>(&self, written: &Result<T, PersistError>) {
        let outcomes = self.memo::<CaptureWriteOutcomes>();
        let counter = match written {
            Ok(_) => &outcomes.saved,
            Err(error) => match capture_retry::classify(error) {
                WriteFailure::Refused(_) => return,
                WriteFailure::Temporary(_) | WriteFailure::Other(_) => &outcomes.failed,
            },
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    pub fn take_capture_write_counts(&self) -> CaptureWriteCounts {
        let outcomes = self.memo::<CaptureWriteOutcomes>();
        CaptureWriteCounts {
            saved: outcomes.saved.swap(0, Ordering::Relaxed),
            failed: outcomes.failed.swap(0, Ordering::Relaxed),
        }
    }

    pub async fn latest_capture_write_at(&self) -> Result<Option<DateTime<Utc>>, PersistError> {
        let memo = self.memo::<LatestCaptureWrite>();
        if let Some(at) = memo.get() {
            return Ok(Some(at));
        }
        let newest = self.read_latest_capture_write_at().await?;
        if let Some(at) = newest {
            memo.advance(at);
        }
        Ok(memo.get())
    }

    async fn read_latest_capture_write_at(&self) -> Result<Option<DateTime<Utc>>, PersistError> {
        crate::metrics::time_db("latest_capture_write_at", async move {
            let ts = sqlx::query_scalar!("SELECT MAX(created_at) FROM requests.requests")
                .fetch_one(&self.pool)
                .await?;
            Ok(ts)
        })
        .await
    }
}
