use std::collections::{HashMap, HashSet};
use std::sync::{PoisonError, RwLock};

use chrono::{DateTime, Utc};

use crate::held_blocks::BlockKey;
use crate::session_state::current;

#[cfg(test)]
#[path = "holdings_tests.rs"]
mod holdings_tests;

#[cfg(test)]
#[path = "holdings_context_tests.rs"]
mod holdings_context_tests;

const SESSION_CAPACITY: usize = 16_384;

#[derive(Debug, Default)]
pub struct SessionHoldings {
    clients: RwLock<HashSet<String>>,
    declared: RwLock<HashSet<String>>,
    unreachable: RwLock<HashSet<String>>,
    held: RwLock<HashMap<String, HashMap<i64, Held>>>,
    topics: RwLock<HashMap<String, HashMap<String, DateTime<Utc>>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    revision: i32,
    carrier: Option<BlockKey>,
    held_at: DateTime<Utc>,
}

impl Held {
    fn same_placement(&self, revision: i32, carrier: Option<&BlockKey>) -> bool {
        self.revision == revision && self.carrier.as_ref() == carrier
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRow {
    pub session: String,
    pub lesson_id: i64,
    pub revision: i32,
    pub carrier: Option<BlockKey>,
    pub held_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldTopicRow {
    pub session: String,
    pub topic: String,
    pub held_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoredHoldings {
    pub lessons: Vec<HeldRow>,
    pub topics: Vec<HeldTopicRow>,
}

pub fn in_current_context(session: &str, held_at: DateTime<Utc>) -> bool {
    current::current(session).is_none_or(|context| context.began_at <= held_at)
}

impl SessionHoldings {
    pub fn note_client(&self, session: &str) {
        insert_bounded(&self.clients, session);
    }

    pub fn is_client(&self, session: &str) -> bool {
        contains(&self.clients, session)
    }

    pub fn note_declared(&self, session: &str) -> bool {
        insert_bounded(&self.declared, session)
    }

    pub fn is_declared(&self, session: &str) -> bool {
        contains(&self.declared, session)
    }

    pub fn note_unreachable(&self, session: &str) -> bool {
        insert_bounded(&self.unreachable, session)
    }

    pub fn restore_declared(&self, sessions: Vec<String>) {
        self.declared
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(sessions);
    }

    pub fn holds(&self, session: &str, lesson_id: i64, revision: i32) -> bool {
        self.holds_known(session, lesson_id, revision)
            .unwrap_or(true)
    }

    pub fn holds_known(&self, session: &str, lesson_id: i64, revision: i32) -> Option<bool> {
        if !crate::state_store::session_memos().is_known(session) {
            return None;
        }
        Some(self.holds_in_memory(session, lesson_id, revision))
    }

    fn holds_in_memory(&self, session: &str, lesson_id: i64, revision: i32) -> bool {
        let carrier = {
            let held = self.held.read().unwrap_or_else(PoisonError::into_inner);
            match held
                .get(session)
                .and_then(|lessons| lessons.get(&lesson_id))
            {
                Some(held)
                    if held.revision == revision && in_current_context(session, held.held_at) =>
                {
                    held.carrier.clone()
                }
                _ => return false,
            }
        };
        carrier.is_none_or(|key| crate::held_blocks::holds(session, &key) != Some(false))
    }

    pub fn hold(&self, session: &str, lessons: &[(i64, i32)]) -> Vec<(i64, i32)> {
        self.hold_with(session, lessons, None)
    }

    pub fn hold_carried(
        &self,
        session: &str,
        lessons: &[(i64, i32)],
        carrier: &BlockKey,
    ) -> Vec<(i64, i32)> {
        self.hold_with(session, lessons, Some(carrier.clone()))
    }

    fn hold_with(
        &self,
        session: &str,
        lessons: &[(i64, i32)],
        carrier: Option<BlockKey>,
    ) -> Vec<(i64, i32)> {
        if lessons.is_empty() {
            return Vec::new();
        }
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        let entry = held.entry(session.to_owned()).or_default();
        let now = Utc::now();
        lessons
            .iter()
            .copied()
            .filter(|(id, revision)| {
                let kept = entry.get(id).is_some_and(|held| {
                    held.same_placement(*revision, carrier.as_ref())
                        && in_current_context(session, held.held_at)
                });
                entry.insert(
                    *id,
                    Held {
                        revision: *revision,
                        carrier: carrier.clone(),
                        held_at: now,
                    },
                );
                !kept
            })
            .collect()
    }

    pub fn hold_topics(&self, session: &str, topics: &[String]) {
        if topics.is_empty() {
            return;
        }
        let now = Utc::now();
        let mut held = self.topics.write().unwrap_or_else(PoisonError::into_inner);
        let entry = held.entry(session.to_owned()).or_default();
        for topic in topics {
            entry.insert(topic.clone(), now);
        }
    }

    pub fn holds_topic(&self, session: &str, topic: &str) -> bool {
        self.topics
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session)
            .and_then(|topics| topics.get(topic))
            .is_some_and(|held_at| in_current_context(session, *held_at))
    }

    pub fn forget(&self, session: &str) {
        self.held
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
        self.topics
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
    }

    pub fn restore_clients(&self, clients: Vec<String>) {
        self.clients
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(clients);
    }

    pub fn apply_restored(&self, restored: RestoredHoldings) {
        self.apply_held_rows(restored.lessons);
        self.apply_topic_rows(restored.topics);
    }

    pub fn apply_held_rows(&self, rows: Vec<HeldRow>) {
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        for row in rows {
            held.entry(row.session)
                .or_default()
                .entry(row.lesson_id)
                .or_insert(Held {
                    revision: row.revision,
                    carrier: row.carrier,
                    held_at: row.held_at,
                });
        }
    }

    pub fn apply_topic_rows(&self, rows: Vec<HeldTopicRow>) {
        let mut held = self.topics.write().unwrap_or_else(PoisonError::into_inner);
        for row in rows {
            let at = held
                .entry(row.session)
                .or_default()
                .entry(row.topic)
                .or_insert(row.held_at);
            *at = (*at).max(row.held_at);
        }
    }
}

fn insert_bounded(set: &RwLock<HashSet<String>>, session: &str) -> bool {
    if contains(set, session) {
        return false;
    }
    let mut sessions = set.write().unwrap_or_else(PoisonError::into_inner);
    if sessions.len() >= SESSION_CAPACITY
        && let Some(evicted) = sessions.iter().next().cloned()
    {
        sessions.remove(&evicted);
    }
    sessions.insert(session.to_owned())
}

fn contains(set: &RwLock<HashSet<String>>, session: &str) -> bool {
    set.read()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(session)
}
