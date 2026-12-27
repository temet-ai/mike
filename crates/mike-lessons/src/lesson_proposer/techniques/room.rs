use std::collections::HashSet;

use crate::store::persistence::lessons::proposals::worked_examples::WorkedFind;

const DRAFTS_PER_SEARCH: usize = 4;
const SHARE_FOR_RECENT: i64 = 2;
const SHARE_FOR_OLDER: i64 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Room {
    slots: usize,
    sessions: HashSet<i64>,
    projects: Vec<i64>,
    pub(super) share_of_daily_calls: i64,
}

impl Room {
    pub(super) fn for_recent() -> Self {
        Self {
            slots: DRAFTS_PER_SEARCH,
            sessions: HashSet::new(),
            projects: Vec::new(),
            share_of_daily_calls: SHARE_FOR_RECENT,
        }
    }

    pub(super) fn left_for_older(self) -> Option<Self> {
        (self.slots > 0).then_some(Self {
            share_of_daily_calls: SHARE_FOR_OLDER,
            ..self
        })
    }

    fn priority(&self, picked: &[WorkedFind], find: &WorkedFind) -> (bool, usize, usize) {
        let signal = picked.iter().filter(|p| p.signal == find.signal).count();
        let project = self
            .projects
            .iter()
            .filter(|&&id| id == find.project_id)
            .count();
        (signal != 0, project, signal)
    }

    pub(super) fn pick(&mut self, mut finds: Vec<WorkedFind>) -> Vec<WorkedFind> {
        let mut seen = self.sessions.clone();
        finds.retain(|find| seen.insert(find.session_id));
        let mut picked = Vec::with_capacity(self.slots.min(finds.len()));
        while self.slots > 0 {
            let next = finds
                .iter()
                .enumerate()
                .min_by_key(|(_, find)| self.priority(&picked, find));
            let Some((index, _)) = next else {
                break;
            };
            let find = finds.remove(index);
            self.projects.push(find.project_id);
            self.sessions.insert(find.session_id);
            self.slots -= 1;
            picked.push(find);
        }
        picked
    }
}

#[cfg(test)]
#[path = "room_tests.rs"]
mod tests;
