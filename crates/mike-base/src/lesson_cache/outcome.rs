use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::marks::LessonOutcome;
use super::use_probability::UseRecord;

const RELOAD_EVERY: Duration = Duration::from_secs(600);

#[derive(Debug, Default)]
pub struct Outcomes {
    by_lesson: HashMap<i64, LessonOutcome>,
    loaded_at: Option<Instant>,
}

impl Outcomes {
    pub fn due(&self, now: Instant) -> bool {
        self.loaded_at
            .is_none_or(|at| now.duration_since(at) >= RELOAD_EVERY)
    }

    pub fn replace(&mut self, rows: Vec<LessonOutcome>, now: Instant) {
        self.by_lesson = rows.into_iter().map(|row| (row.lesson_id, row)).collect();
        self.loaded_at = Some(now);
    }

    pub fn touch(&mut self, now: Instant) {
        self.loaded_at = Some(now);
    }

    pub fn weight(&self, lesson_id: i64) -> f32 {
        self.by_lesson.get(&lesson_id).map_or(1.0, factor)
    }

    pub fn record(&self, lesson_id: i64) -> UseRecord {
        self.by_lesson
            .get(&lesson_id)
            .map(record_of)
            .unwrap_or_default()
    }
}

fn record_of(outcome: &LessonOutcome) -> UseRecord {
    UseRecord {
        judged: outcome.judged_all,
        applicable: outcome.judged,
        used: outcome.used,
    }
}

pub fn factor(outcome: &LessonOutcome) -> f32 {
    record_of(outcome).match_weight() as f32
}
