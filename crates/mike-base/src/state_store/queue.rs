use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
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
    accepting: AtomicBool,
}

static QUEUE: LazyLock<Arc<WriteQueue>> = LazyLock::new(|| Arc::new(WriteQueue::default()));

pub fn queue() -> &'static Arc<WriteQueue> {
    &QUEUE
}

impl WriteQueue {
    pub fn set_accepting(&self, accepting: bool) {
        self.accepting.store(accepting, Ordering::Release);
    }

    pub fn is_accepting(&self) -> bool {
        self.accepting.load(Ordering::Acquire)
    }

    pub fn put(&self, key: RowKey, value: RowValue) {
        if !self.is_accepting() {
            return;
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

    pub fn pending_value(&self, key: &RowKey) -> Option<RowValue> {
        self.lock().get(key).map(|pending| pending.value.clone())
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
