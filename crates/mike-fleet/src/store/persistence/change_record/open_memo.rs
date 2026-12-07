use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::bounded_map::BoundedMap;
use crate::change_record::OpenChange;

const CHECKOUT_CAPACITY: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Watermark {
    pub newest: Option<i64>,
    pub revision: u64,
}

#[derive(Debug, Clone)]
struct Entry {
    at: Watermark,
    rows: Arc<Vec<OpenChange>>,
}

struct Inner {
    revision: AtomicU64,
    entries: BoundedMap<String, Entry>,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            revision: AtomicU64::new(0),
            entries: BoundedMap::new(CHECKOUT_CAPACITY),
        }
    }
}

impl fmt::Debug for Inner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inner")
            .field("revision", &self.revision)
            .field("entries", &self.entries.len())
            .finish()
    }
}

#[derive(Debug, Clone, Default)]
pub struct OpenChangesMemo {
    inner: Arc<Inner>,
}

impl OpenChangesMemo {
    pub fn revision(&self) -> u64 {
        self.inner.revision.load(Ordering::Acquire)
    }

    pub fn revise(&self) {
        self.inner.revision.fetch_add(1, Ordering::AcqRel);
    }

    pub fn get(&self, checkout: &str, at: Watermark) -> Option<Arc<Vec<OpenChange>>> {
        let entry = self.inner.entries.get(&checkout.to_owned())?;
        (entry.at == at).then_some(entry.rows)
    }

    pub fn remember(&self, checkout: &str, at: Watermark, rows: Arc<Vec<OpenChange>>) {
        if at.revision != self.revision() {
            return;
        }
        self.inner
            .entries
            .insert(checkout.to_owned(), Entry { at, rows });
    }
}

#[cfg(test)]
#[path = "open_memo_tests.rs"]
pub mod open_memo_tests;
