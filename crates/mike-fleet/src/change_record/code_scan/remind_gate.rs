use std::time::{Duration, Instant};

const IGNORED_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);
const COMMIT_BACKSTOP: Duration = Duration::from_secs(600);

pub(super) struct RemindGate {
    ignored_at: Option<Instant>,
    reminded_at: Option<Instant>,
    reminded_commit: Option<i64>,
}

impl RemindGate {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            ignored_at: Some(now),
            reminded_at: None,
            reminded_commit: None,
        }
    }

    pub(super) fn note_ignored(&mut self, ignored: i64, now: Instant) {
        if ignored > 0 {
            self.ignored_at = Some(now);
        }
    }

    pub(super) fn due(&self, newest_commit: Option<i64>, now: Instant) -> bool {
        let ignored_recently = self
            .ignored_at
            .is_some_and(|at| now.saturating_duration_since(at) < IGNORED_WINDOW);
        if !ignored_recently {
            return false;
        }
        let new_commit =
            newest_commit.is_some_and(|id| self.reminded_commit.is_none_or(|seen| id > seen));
        let backstop = self
            .reminded_at
            .is_none_or(|at| now.saturating_duration_since(at) >= COMMIT_BACKSTOP);
        new_commit || backstop
    }

    pub(super) fn reminded(&mut self, newest_commit: Option<i64>, now: Instant) {
        self.reminded_at = Some(now);
        if newest_commit.is_some() {
            self.reminded_commit = newest_commit;
        }
    }
}

#[cfg(test)]
#[path = "remind_gate_tests.rs"]
mod remind_gate_tests;
