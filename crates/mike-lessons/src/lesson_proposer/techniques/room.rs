use std::collections::{HashMap, HashSet};

use crate::store::persistence::lessons::proposals::worked_examples::WorkedFind;

const DRAFTS_PER_SEARCH: usize = 4;
const SHARE_FOR_RECENT: i64 = 2;
const SHARE_FOR_OLDER: i64 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Room {
    slots: usize,
    sessions: HashSet<i64>,
    pub(super) share_of_daily_calls: i64,
}

impl Room {
    pub(super) fn for_recent() -> Self {
        Self {
            slots: DRAFTS_PER_SEARCH,
            sessions: HashSet::new(),
            share_of_daily_calls: SHARE_FOR_RECENT,
        }
    }

    pub(super) fn left_for_older(self) -> Option<Self> {
        (self.slots > 0).then_some(Self {
            share_of_daily_calls: SHARE_FOR_OLDER,
            ..self
        })
    }

    pub(super) fn pick(&mut self, finds: Vec<WorkedFind>) -> Vec<WorkedFind> {
        let mut seen = self.sessions.clone();
        let mut taken: HashMap<String, usize> = HashMap::new();
        let mut ranked: Vec<(usize, WorkedFind)> = Vec::new();
        for find in finds {
            if seen.insert(find.session_id) {
                let rank = taken.entry(find.signal.clone()).or_default();
                ranked.push((*rank, find));
                *rank += 1;
            }
        }
        ranked.sort_by_key(|(rank, _)| *rank);
        let picked: Vec<WorkedFind> = ranked
            .into_iter()
            .take(self.slots)
            .map(|(_, find)| find)
            .collect();
        self.slots -= picked.len();
        self.sessions
            .extend(picked.iter().map(|find| find.session_id));
        picked
    }
}

#[cfg(test)]
#[path = "room_tests.rs"]
mod tests;
