use std::time::Instant;

use super::lent::Lent;
use super::marks::LessonOutcome;
use super::selection_inputs::UseRecord;

#[derive(Debug, Default)]
pub struct Outcomes(Lent<LessonOutcome>);

impl Outcomes {
    pub fn due(&self, now: Instant) -> bool {
        self.0.due(now)
    }

    pub fn replace(&mut self, rows: Vec<LessonOutcome>, now: Instant) {
        self.0
            .replace(rows.into_iter().map(|row| (row.lesson_id, row)), now);
    }

    pub fn lose(&mut self, now: Instant) {
        self.0.lose(now);
    }

    pub fn forget(&mut self, lessons: &[i64]) {
        self.0.forget(lessons);
    }

    pub fn weight(&self, lesson_id: i64) -> f32 {
        self.0.get(lesson_id, Instant::now()).map_or(1.0, factor)
    }

    pub fn record(&self, lesson_id: i64) -> UseRecord {
        self.0
            .get(lesson_id, Instant::now())
            .map(record_of)
            .unwrap_or_default()
    }
}

fn record_of(outcome: &LessonOutcome) -> UseRecord {
    UseRecord {
        judged: outcome.judged_all,
        applicable: outcome.judged,
        told: outcome.used + outcome.corrected_anyway + outcome.ignored,
        used: outcome.used,
    }
}

pub fn factor(outcome: &LessonOutcome) -> f32 {
    record_of(outcome).match_weight() as f32
}
