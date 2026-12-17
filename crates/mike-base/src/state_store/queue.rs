use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::Instant;
use uuid::Uuid;

use super::rows::{RowKey, RowValue};

pub const BATCH_KEYS: usize = 500;

#[derive(Debug, Clone)]
pub(crate) struct Pending {
    pub value: RowValue,
    pub retry: Option<Retry>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Retry {
    pub failing_since: Instant,
    pub next_at: Instant,
    pub delay: Duration,
}

#[derive(Debug, Default)]
pub struct WriteQueue {
    pending: Mutex<BTreeMap<RowKey, Pending>>,
    wake: Notify,
    mode: AtomicU8,
}

const IDLE: u8 = 0;
const ACCEPTING: u8 = 1;
const STOPPED: u8 = 2;

static QUEUE: LazyLock<Arc<WriteQueue>> = LazyLock::new(|| Arc::new(WriteQueue::default()));

pub fn queue() -> &'static Arc<WriteQueue> {
    &QUEUE
}

impl WriteQueue {
    pub fn set_accepting(&self, accepting: bool) {
        let mode = if accepting { ACCEPTING } else { IDLE };
        self.mode.store(mode, Ordering::Release);
    }

    pub fn stop(&self) {
        self.mode.store(STOPPED, Ordering::Release);
    }

    pub fn put(&self, key: RowKey, value: RowValue) {
        match self.mode.load(Ordering::Acquire) {
            ACCEPTING => {}
            STOPPED => {
                super::health::note_gave_up(&key, "accepted after the state writer stopped");
                return;
            }
            _ => return,
        }
        let len = {
            let mut pending = self.lock();
            pending.insert(key, Pending { value, retry: None });
            pending.len()
        };
        if len >= BATCH_KEYS {
            self.wake.notify_one();
        }
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    pub fn pending_for_session(&self, session: Uuid) -> Vec<(RowKey, RowValue)> {
        self.lock()
            .iter()
            .filter(|(key, _)| key.session() == Some(session))
            .map(|(key, pending)| (key.clone(), pending.value.clone()))
            .collect()
    }

    pub(crate) fn take_due(&self, now: Instant, all: bool) -> Vec<(RowKey, Pending)> {
        let mut pending = self.lock();
        let due: Vec<RowKey> = pending
            .iter()
            .filter(|(_, p)| all || p.retry.is_none_or(|retry| retry.next_at <= now))
            .map(|(key, _)| key.clone())
            .collect();
        due.into_iter()
            .filter_map(|key| pending.remove(&key).map(|p| (key, p)))
            .collect()
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn drained_for_tests(&self) -> usize {
        self.take_due(Instant::now(), true).len()
    }

    pub(crate) fn requeue(&self, key: RowKey, pending: Pending) {
        self.lock().entry(key).or_insert(pending);
    }

    pub(crate) async fn notified(&self) {
        self.wake.notified().await;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<RowKey, Pending>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
