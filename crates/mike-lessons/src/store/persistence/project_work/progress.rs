use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::{Claim, WaitingLesson};

const MAX_REFUSALS: i32 = 8;
const MAX_ERROR_CHARS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub lesson_id: i64,
    pub revision: i32,
    pub attempts: i32,
    pub retry_at: Option<DateTime<Utc>>,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unanswered {
    pub lesson_id: i64,
    pub tried_at: DateTime<Utc>,
    pub error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub refused: Vec<Refusal>,
    pub unanswered: Vec<Unanswered>,
    pub answered: bool,
}

impl Progress {
    pub fn of(claim: &Claim) -> Self {
        Self {
            refused: claim.refused.0.clone(),
            unanswered: claim.unanswered.0.clone(),
            answered: false,
        }
    }

    pub fn answered(&mut self, lesson: &WaitingLesson) {
        self.answered = true;
        self.unanswered.retain(|entry| entry.lesson_id != lesson.id);
    }

    pub fn refuse(&mut self, lesson: &WaitingLesson, error: &str, now: DateTime<Utc>) {
        self.answered(lesson);
        let before = self
            .refused
            .iter()
            .find(|entry| entry.lesson_id == lesson.id && entry.revision == lesson.revision)
            .map_or(0, |entry| entry.attempts);
        let attempts = before.saturating_add(1);
        self.refused.retain(|entry| entry.lesson_id != lesson.id);
        self.refused.push(Refusal {
            lesson_id: lesson.id,
            revision: lesson.revision,
            attempts,
            retry_at: refusal_delay(attempts).map(|delay| now + delay),
            error: shortened(error),
        });
    }

    pub fn leave_unanswered(&mut self, lesson: &WaitingLesson, error: &str, now: DateTime<Utc>) {
        self.unanswered.retain(|entry| entry.lesson_id != lesson.id);
        self.unanswered.push(Unanswered {
            lesson_id: lesson.id,
            tried_at: now,
            error: shortened(error),
        });
    }
}

pub(super) fn shortened(error: &str) -> String {
    error.chars().take(MAX_ERROR_CHARS).collect()
}

fn doubling(first_secs: i64, times: i32, ceiling_secs: i64) -> Duration {
    let factor = 1_i64 << times.clamp(0, 16);
    Duration::seconds((first_secs * factor).min(ceiling_secs))
}

pub(super) fn refusal_delay(attempts: i32) -> Option<Duration> {
    (attempts < MAX_REFUSALS).then(|| doubling(60, attempts - 1, 3_600))
}

pub(super) fn wait_delay(waits_before: i32) -> Duration {
    doubling(30, waits_before, 600)
}

pub(super) fn retry_delay(attempts_before: i32) -> Duration {
    doubling(30, attempts_before, 3_600)
}
