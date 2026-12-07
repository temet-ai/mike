use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use super::rows::RowKey;

static UNRECORDED_STATE_WRITES: AtomicU64 = AtomicU64::new(0);
static STATE_READ_TIMEOUTS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StateHealth {
    pub unrecorded_state_writes: u64,
    pub state_read_timeouts: u64,
}

pub fn health() -> StateHealth {
    StateHealth {
        unrecorded_state_writes: UNRECORDED_STATE_WRITES.load(Ordering::Relaxed),
        state_read_timeouts: STATE_READ_TIMEOUTS.load(Ordering::Relaxed),
    }
}

pub fn unrecorded_state_writes() -> u64 {
    UNRECORDED_STATE_WRITES.load(Ordering::Relaxed)
}

pub(crate) fn note_gave_up(key: &RowKey, reason: &str) {
    UNRECORDED_STATE_WRITES.fetch_add(1, Ordering::Relaxed);
    tracing::error!(
        table = key.table().name(),
        key = ?key,
        reason,
        "gave up a state write: this state fact is not saved"
    );
}

pub fn note_read_timeout(what: &str) {
    STATE_READ_TIMEOUTS.fetch_add(1, Ordering::Relaxed);
    tracing::warn!(
        what,
        "a state read did not answer in time; reading the state as unknown"
    );
}
