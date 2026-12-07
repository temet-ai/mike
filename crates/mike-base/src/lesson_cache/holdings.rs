use std::collections::{HashMap, HashSet};
use std::sync::{PoisonError, RwLock};

use crate::held_blocks::BlockKey;

#[cfg(test)]
#[path = "holdings_tests.rs"]
mod holdings_tests;

const SESSION_CAPACITY: usize = 16_384;

#[derive(Debug, Default)]
pub struct SessionHoldings {
    clients: RwLock<HashSet<String>>,
    declared: RwLock<HashSet<String>>,
    unreachable: RwLock<HashSet<String>>,
    held: RwLock<HashMap<String, HashMap<i64, Held>>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    revision: i32,
    carrier: Option<BlockKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRow {
    pub session: String,
    pub lesson_id: i64,
    pub revision: i32,
    pub carrier: Option<BlockKey>,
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
                Some(held) if held.revision == revision => held.carrier.clone(),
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
        lessons
            .iter()
            .copied()
            .filter(|(id, revision)| {
                let held = Held {
                    revision: *revision,
                    carrier: carrier.clone(),
                };
                entry.insert(*id, held.clone()) != Some(held)
            })
            .collect()
    }

    pub fn forget(&self, session: &str) {
        self.held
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

    pub fn apply_held_rows(&self, rows: Vec<HeldRow>) {
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        for row in rows {
            held.entry(row.session)
                .or_default()
                .entry(row.lesson_id)
                .or_insert(Held {
                    revision: row.revision,
                    carrier: row.carrier,
                });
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
