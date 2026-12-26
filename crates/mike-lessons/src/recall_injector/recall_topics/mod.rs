use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use chrono::{DateTime, TimeDelta, Utc};
use tokio::sync::mpsc::UnboundedSender;

use crate::store::persistence::PersistHandle;

pub mod store;

pub use store::{reload, start, start_with};

pub(crate) const MAPPING_LIFETIME: TimeDelta = TimeDelta::hours(24);
pub(crate) const UNMAPPED_LIFETIME: TimeDelta = TimeDelta::hours(1);
pub(crate) const CAPACITY: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    Mapped(String),
    Unmapped,
}

impl Known {
    fn lifetime(&self) -> TimeDelta {
        match self {
            Self::Mapped(_) => MAPPING_LIFETIME,
            Self::Unmapped => UNMAPPED_LIFETIME,
        }
    }

    fn from_mapped(mapped: Option<String>) -> Self {
        mapped.map_or(Self::Unmapped, Self::Mapped)
    }

    fn mapped(&self) -> Option<String> {
        match self {
            Self::Mapped(mapped) => Some(mapped.clone()),
            Self::Unmapped => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    known: Known,
    at: DateTime<Utc>,
}

impl Entry {
    fn live(&self, now: DateTime<Utc>) -> bool {
        now.signed_duration_since(self.at) < self.known.lifetime()
    }
}

type Key = (i64, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicRow {
    pub project_id: i64,
    pub topic: String,
    pub mapped: Option<String>,
    pub seen_at: DateTime<Utc>,
}

#[derive(Debug)]
pub(crate) struct Accepted {
    pub(crate) seq: u64,
    pub(crate) row: TopicRow,
}

#[derive(Debug, Default)]
struct Entries {
    map: HashMap<Key, Entry>,
    pending: HashMap<Key, (u64, Entry)>,
    next_seq: u64,
}

impl Entries {
    fn insert(&mut self, key: Key, entry: Entry, now: DateTime<Utc>) {
        if !self.map.contains_key(&key) && self.map.len() >= CAPACITY {
            self.map.retain(|_, entry| entry.live(now));
        }
        if !self.map.contains_key(&key) && self.map.len() >= CAPACITY {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, entry)| entry.at)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                self.map.remove(&oldest);
            }
        }
        self.map.insert(key, entry);
    }
}

#[derive(Debug, Default)]
pub struct RecallTopics {
    entries: Mutex<Entries>,
    writer: OnceLock<UnboundedSender<Accepted>>,
}

impl RecallTopics {
    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, project: i64, typed: &str, now: DateTime<Utc>) -> Option<Known> {
        self.lock()
            .map
            .get(&(project, typed.to_owned()))
            .filter(|entry| entry.live(now))
            .map(|entry| entry.known.clone())
    }

    pub fn put(&self, project: i64, typed: &str, known: Known, now: DateTime<Utc>) {
        let entry = Entry { known, at: now };
        let key = (project, typed.to_owned());
        let mut entries = self.lock();
        entries.insert(key.clone(), entry.clone(), now);
        let Some(writer) = self.writer.get() else {
            return;
        };
        entries.next_seq += 1;
        let seq = entries.next_seq;
        let row = TopicRow {
            project_id: project,
            topic: key.1.clone(),
            mapped: entry.known.mapped(),
            seen_at: entry.at,
        };
        if writer.send(Accepted { seq, row }).is_ok() {
            entries.pending.insert(key, (seq, entry));
        }
    }

    pub fn len(&self) -> usize {
        self.lock().map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().map.is_empty()
    }

    pub fn pending(&self) -> usize {
        self.lock().pending.len()
    }

    pub fn replace(&self, rows: Vec<TopicRow>, now: DateTime<Utc>) {
        let mut entries = self.lock();
        let mut fresh = Entries {
            map: HashMap::with_capacity(rows.len().min(CAPACITY)),
            pending: std::mem::take(&mut entries.pending),
            next_seq: entries.next_seq,
        };
        for row in rows {
            let entry = Entry {
                known: Known::from_mapped(row.mapped),
                at: row.seen_at,
            };
            if entry.live(now) {
                fresh.insert((row.project_id, row.topic), entry, now);
            }
        }
        let accepted: Vec<(Key, Entry)> = fresh
            .pending
            .iter()
            .map(|(key, (_, entry))| (key.clone(), entry.clone()))
            .collect();
        for (key, entry) in accepted {
            fresh.insert(key, entry, now);
        }
        *entries = fresh;
    }

    pub(crate) fn committed(&self, done: &[(i64, String, u64)]) {
        let mut entries = self.lock();
        for (project, topic, seq) in done {
            let key = (*project, topic.clone());
            if entries.pending.get(&key).is_some_and(|(at, _)| at == seq) {
                entries.pending.remove(&key);
            }
        }
    }

    pub(crate) fn attach_writer(&self, writer: UnboundedSender<Accepted>) -> bool {
        self.writer.set(writer).is_ok()
    }

    pub fn expand(&self, project: i64, typed: &[String], now: DateTime<Utc>) -> Vec<String> {
        let mut read = typed.to_vec();
        for topic in typed {
            if let Some(Known::Mapped(mapped)) = self.get(project, topic, now)
                && !read.contains(&mapped)
            {
                read.push(mapped);
            }
        }
        read
    }

    pub fn unasked(&self, project: i64, typed: &[String], now: DateTime<Utc>) -> Vec<String> {
        typed
            .iter()
            .filter(|topic| self.get(project, topic, now).is_none())
            .cloned()
            .collect()
    }
}

pub fn expand(persist: &PersistHandle, project: i64, typed: &[String]) -> Vec<String> {
    persist
        .memo::<RecallTopics>()
        .expand(project, typed, Utc::now())
}

pub fn mapped(persist: &PersistHandle, project: i64, typed: &str) -> Option<String> {
    persist
        .memo::<RecallTopics>()
        .get(project, typed, Utc::now())
        .and_then(|known| known.mapped())
}

pub fn unasked(persist: &PersistHandle, project: i64, typed: &[String]) -> Vec<String> {
    persist
        .memo::<RecallTopics>()
        .unasked(project, typed, Utc::now())
}

pub fn mark_asked(persist: &PersistHandle, project: i64, typed: &[String]) {
    let topics = persist.memo::<RecallTopics>();
    let now = Utc::now();
    for topic in typed {
        topics.put(project, topic, Known::Unmapped, now);
    }
}

pub fn remember(persist: &PersistHandle, project: i64, typed: &str, mapped: &str) {
    persist.memo::<RecallTopics>().put(
        project,
        typed,
        Known::Mapped(mapped.to_owned()),
        Utc::now(),
    );
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod db_tests;
