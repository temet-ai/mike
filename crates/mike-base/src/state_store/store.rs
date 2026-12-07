use std::hash::Hash;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use futures::future::BoxFuture;
use lru::LruCache;

use super::health::note_read_timeout;
use super::queue::{WriteQueue, queue};
use super::rows::{RowKey, RowValue};
use super::session::Read;
use crate::store::persistence::PersistError;

pub trait KeySource<K, V>: Send + Sync {
    fn load<'a>(&'a self, key: &'a K) -> BoxFuture<'a, Result<Option<V>, PersistError>>;
}

pub trait StateRow<K>: Clone + Send + Sync + 'static {
    fn row(key: &K, value: Option<&Self>) -> Option<(RowKey, RowValue)>;
}

pub struct StateStore<K, V> {
    entries: Mutex<LruCache<K, Option<V>>>,
    source: RwLock<Option<Arc<dyn KeySource<K, V>>>>,
    complete: AtomicBool,
    queue: Arc<WriteQueue>,
    name: &'static str,
}

impl<K, V> StateStore<K, V>
where
    K: Hash + Eq + Clone + Send + Sync + 'static,
    V: StateRow<K>,
{
    pub fn new(name: &'static str, capacity: usize) -> Self {
        Self::with_queue(name, capacity, queue().clone())
    }

    pub fn with_queue(name: &'static str, capacity: usize, queue: Arc<WriteQueue>) -> Self {
        Self {
            entries: Mutex::new(LruCache::new(
                NonZeroUsize::new(capacity.max(1)).unwrap_or(NonZeroUsize::MIN),
            )),
            source: RwLock::new(None),
            complete: AtomicBool::new(false),
            queue,
            name,
        }
    }

    pub fn install_source(&self, source: Arc<dyn KeySource<K, V>>) {
        *self.source.write().unwrap_or_else(PoisonError::into_inner) = Some(source);
    }

    pub fn fill(&self, rows: impl IntoIterator<Item = (K, V)>, complete: bool) {
        let mut entries = self.lock();
        for (key, value) in rows {
            entries.put(key, Some(value));
        }
        if complete {
            self.complete.store(true, Ordering::Release);
        }
    }

    pub fn get(&self, key: &K) -> Read<V> {
        match self.lock().get(key) {
            Some(value) => Read::Known(value.clone()),
            None if self.reads_absent_on_miss() => Read::Known(None),
            None => Read::Unknown,
        }
    }

    fn reads_absent_on_miss(&self) -> bool {
        self.complete.load(Ordering::Acquire)
            || self
                .source
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .is_none()
    }

    pub async fn get_or_load(&self, key: &K, budget: Duration) -> Read<V> {
        if let Read::Known(value) = self.get(key) {
            return Read::Known(value);
        }
        let Some(source) = self
            .source
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return Read::Known(None);
        };
        match tokio::time::timeout(budget, source.load(key)).await {
            Ok(Ok(value)) => {
                let mut entries = self.lock();
                let kept = entries.get_or_insert(key.clone(), || value).clone();
                Read::Known(kept)
            }
            Ok(Err(error)) => {
                tracing::warn!(store = self.name, %error, "could not read a state row");
                note_read_timeout(self.name);
                Read::Unknown
            }
            Err(_) => {
                note_read_timeout(self.name);
                Read::Unknown
            }
        }
    }

    pub fn put(&self, key: K, value: V) {
        if let Some((row, row_value)) = V::row(&key, Some(&value)) {
            self.queue.put(row, row_value);
        }
        self.lock().put(key, Some(value));
    }

    pub fn delete(&self, key: K) {
        if let Some((row, row_value)) = V::row(&key, None) {
            self.queue.put(row, row_value);
        }
        self.lock().put(key, None);
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, LruCache<K, Option<V>>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod store_tests;
