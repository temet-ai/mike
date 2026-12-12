use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;
use uuid::Uuid;

use super::topic::Mapping;

const CAPACITY: usize = 256;
const MAX_PENDING: usize = 8;
const RETAIN_FOR: Duration = Duration::from_secs(600);
const VALID_FOR: Duration = Duration::from_secs(30);
const RETRY_AFTER: Duration = Duration::from_secs(60);

pub(super) type Stamp = Option<(u64, Vec<u64>)>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub session: Uuid,
    pub project: i64,
    pub context: i64,
    pub input: String,
}

#[derive(Clone)]
pub(super) struct Completed {
    pub catalog: Vec<String>,
    pub generation: i64,
    pub mappings: Vec<Mapping>,
}

struct Entry {
    completed: Option<Completed>,
    stamp: Stamp,
    checked: Instant,
    touched: Instant,
    pending: Option<u64>,
    retry_after: Option<Instant>,
}

#[derive(Default)]
struct Entries {
    next: u64,
    entries: HashMap<Key, Entry>,
}

pub(super) struct Cache {
    entries: Mutex<Entries>,
    slots: Arc<Semaphore>,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            entries: Mutex::new(Entries::default()),
            slots: Arc::new(Semaphore::new(MAX_PENDING)),
        }
    }
}

pub(super) enum Lookup {
    Ready(Vec<Mapping>),
    Pending,
    Start(Work),
}

pub(super) struct Work {
    pub previous: Option<Completed>,
    cache: Arc<Cache>,
    key: Key,
    stamp: Stamp,
    ticket: u64,
    _permit: OwnedSemaphorePermit,
}

impl Cache {
    #[cfg(test)]
    pub(super) fn pending_count(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entries
            .values()
            .filter(|entry| entry.pending.is_some())
            .count()
    }

    pub fn lookup(self: &Arc<Self>, key: Key, stamp: Stamp, now: Instant) -> Lookup {
        let mut state = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        state.entries.retain(|_, entry| {
            entry.pending.is_some() || now.duration_since(entry.touched) < RETAIN_FOR
        });
        if let Some(entry) = state.entries.get_mut(&key) {
            entry.touched = now;
            if entry.stamp == stamp
                && now.duration_since(entry.checked) < VALID_FOR
                && let Some(completed) = &entry.completed
            {
                return Lookup::Ready(completed.mappings.clone());
            }
            if entry.pending.is_some() || entry.retry_after.is_some_and(|at| at > now) {
                return Lookup::Pending;
            }
        }
        let Ok(permit) = self.slots.clone().try_acquire_owned() else {
            return Lookup::Pending;
        };
        if !state.entries.contains_key(&key) && state.entries.len() >= CAPACITY {
            let oldest = state
                .entries
                .iter()
                .filter(|(_, entry)| entry.pending.is_none())
                .min_by_key(|(_, entry)| entry.touched)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else {
                return Lookup::Pending;
            };
            state.entries.remove(&oldest);
        }
        state.next = state.next.wrapping_add(1);
        let ticket = state.next;
        let entry = state.entries.entry(key.clone()).or_insert_with(|| Entry {
            completed: None,
            stamp: stamp.clone(),
            checked: now,
            touched: now,
            pending: None,
            retry_after: None,
        });
        entry.pending = Some(ticket);
        Lookup::Start(Work {
            previous: entry.completed.clone(),
            cache: self.clone(),
            key,
            stamp,
            ticket,
            _permit: permit,
        })
    }
}

impl Work {
    pub fn invalidate(self) {
        let mut state = self
            .cache
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = state.entries.get_mut(&self.key)
            && entry.pending == Some(self.ticket)
        {
            entry.pending = None;
            entry.retry_after = None;
            entry.checked = Instant::now() - VALID_FOR;
        }
    }

    pub fn complete(self, completed: Completed) {
        let mut state = self
            .cache
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = state.entries.get_mut(&self.key)
            && entry.pending == Some(self.ticket)
        {
            entry.completed = Some(completed);
            entry.stamp = self.stamp.clone();
            entry.checked = Instant::now();
            entry.pending = None;
            entry.retry_after = None;
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let mut state = self
            .cache
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = state.entries.get_mut(&self.key)
            && entry.pending == Some(self.ticket)
        {
            entry.pending = None;
            entry.retry_after = Some(Instant::now() + RETRY_AFTER);
        }
    }
}

#[cfg(test)]
#[path = "topic_cache_tests.rs"]
mod tests;
