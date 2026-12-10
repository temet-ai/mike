use std::sync::atomic::{AtomicU64, Ordering};

use super::PersistHandle;

#[derive(Default)]
struct CaptureWriteTally {
    succeeded: AtomicU64,
    failed: AtomicU64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CaptureWrites {
    pub succeeded: u64,
    pub failed: u64,
}

impl CaptureWrites {
    pub fn since(self, earlier: CaptureWrites) -> CaptureWrites {
        CaptureWrites {
            succeeded: self.succeeded.saturating_sub(earlier.succeeded),
            failed: self.failed.saturating_sub(earlier.failed),
        }
    }
}

impl PersistHandle {
    pub fn note_capture_write_outcome(&self, succeeded: bool) {
        let tally = self.memo::<CaptureWriteTally>();
        let counter = if succeeded {
            &tally.succeeded
        } else {
            &tally.failed
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    pub fn capture_writes(&self) -> CaptureWrites {
        let tally = self.memo::<CaptureWriteTally>();
        CaptureWrites {
            succeeded: tally.succeeded.load(Ordering::Relaxed),
            failed: tally.failed.load(Ordering::Relaxed),
        }
    }
}
