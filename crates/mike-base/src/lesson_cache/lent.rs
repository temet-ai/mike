use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(super) const HOLDS_FOR: Duration = Duration::from_secs(1_800);
const READ_EVERY: Duration = Duration::from_secs(600);
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(super) struct Lent<T> {
    by_lesson: HashMap<i64, T>,
    read_at: Option<Instant>,
    next_after: Duration,
}

impl<T> Default for Lent<T> {
    fn default() -> Self {
        Self {
            by_lesson: HashMap::new(),
            read_at: None,
            next_after: READ_EVERY,
        }
    }
}

impl<T> Lent<T> {
    pub fn due(&self, now: Instant) -> bool {
        self.read_at
            .is_none_or(|at| now.saturating_duration_since(at) >= self.next_after)
    }

    pub fn replace(&mut self, rows: impl Iterator<Item = (i64, T)>, now: Instant) {
        self.by_lesson = rows.collect();
        self.read_at = Some(now);
        self.next_after = READ_EVERY;
    }

    pub fn lose(&mut self, now: Instant) {
        self.by_lesson = HashMap::new();
        self.read_at = Some(now);
        self.next_after = TRY_AGAIN_AFTER;
    }

    pub fn forget(&mut self, lessons: &[i64]) {
        for lesson in lessons {
            self.by_lesson.remove(lesson);
        }
    }

    pub fn get(&self, lesson_id: i64, now: Instant) -> Option<&T> {
        let age = now.saturating_duration_since(self.read_at?);
        self.by_lesson.get(&lesson_id).filter(|_| age < HOLDS_FOR)
    }
}

#[cfg(test)]
#[path = "lent_tests.rs"]
mod tests;
