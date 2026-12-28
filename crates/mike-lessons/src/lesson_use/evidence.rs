use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;

use crate::lesson_cache::wording::Wording;
use crate::lesson_cache::{LessonKind, SelectionInputs, UseRecord};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::lesson_situation::{has_situation, last_part};
use crate::memory_keeper::resolve_text::{operator_text, typed_words};

pub const SERVED_AFTER_MINUTES: i64 = 20;

#[derive(Debug, Clone, Default, PartialEq, Deserialize, sqlx::FromRow)]
#[serde(default)]
pub struct Supply {
    pub item_id: i64,
    pub lesson_id: i64,
    pub session_id: i64,
    pub family_id: i64,
    pub request_id: i64,
    pub supplied_at: DateTime<Utc>,
    pub chance: f64,
    pub kept_back_are_read: bool,
    pub stayed_back: bool,
    #[serde(default)]
    pub place_score: Option<f64>,
    #[serde(default)]
    pub match_score: Option<f64>,
    pub kind: String,
    pub lesson: String,
    pub project: String,
    pub reworded: bool,
    pub program: bool,
    pub prompt: Option<String>,
    pub asked_request: Option<String>,
    pub earlier_ask: Option<String>,
    pub earlier_answer: Option<String>,
    pub prompt_match: Option<f64>,
    pub recent_match: Option<f64>,
    pub state: Option<Vec<f32>>,
    pub turns: Vec<i64>,
    pub lesson_row: Option<serde_json::Value>,
    pub recorded: Option<serde_json::Value>,
    pub asked_model: Option<String>,
    pub asked_chance: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Said {
    pub applied: Option<bool>,
    pub used: Option<bool>,
}

impl Said {
    fn of(applicable: Option<bool>, both_ways: bool, verdict: Option<&str>) -> Option<Self> {
        let used = match verdict {
            Some("used") => Some(true),
            Some("ignored") => Some(false),
            _ => None,
        };
        let against_itself = match applicable {
            Some(false) => used.is_some(),
            Some(true) => verdict == Some("not_applicable"),
            None => false,
        };
        let said = Self {
            applied: applicable.filter(|_| both_ways),
            used,
        };
        let known = said.applied.is_some() || said.used.is_some();
        (known && !against_itself).then_some(said)
    }
}

pub const READ_BY_A_SESSION: &str = "session_observation_v1";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, sqlx::FromRow)]
pub struct Reading {
    pub about_the_work: Option<bool>,
    pub asked_situation: Option<bool>,
    pub comes_up: Option<bool>,
}

impl Reading {
    pub fn applied(&self, situational: bool) -> Option<bool> {
        let about_the_work = self.about_the_work?;
        if !situational && self.asked_situation != Some(true) {
            return Some(about_the_work);
        }
        let comes_up = self.comes_up?;
        (about_the_work || !comes_up).then_some(comes_up)
    }
}

const INDEPENDENT_WRITERS: [&str; 4] = ["operator", "git", "session", "code"];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, sqlx::FromRow)]
pub struct ReceiptRow {
    pub item_id: i64,
    pub revision: i32,
    pub applicable: Option<bool>,
    pub both_ways: bool,
    pub verdict: Option<String>,
    pub available_at: DateTime<Utc>,
    pub superseded_at: Option<DateTime<Utc>>,
    pub writer: String,
    pub source: String,
    pub source_key: String,
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub reading: Reading,
}

impl ReceiptRow {
    pub fn said(&self, situational: bool) -> Option<Said> {
        if self.source != READ_BY_A_SESSION {
            return self.settled();
        }
        let applied = self.reading.applied(situational)?;
        Some(Said {
            applied: Some(applied),
            used: None,
        })
    }

    pub fn settled(&self) -> Option<Said> {
        let is_direct =
            self.source != READ_BY_A_SESSION && INDEPENDENT_WRITERS.contains(&self.writer.as_str());
        is_direct
            .then(|| Said::of(self.applicable, self.both_ways, self.verdict.as_deref()))
            .flatten()
    }

    pub fn in_force_at(&self, at: DateTime<Utc>) -> bool {
        self.available_at <= at && self.superseded_at.is_none_or(|until| until > at)
    }

    pub fn served_from(&self) -> DateTime<Utc> {
        self.available_at + Duration::minutes(SERVED_AFTER_MINUTES)
    }

    pub fn served_until(&self) -> Option<DateTime<Utc>> {
        self.superseded_at
            .map(|at| at + Duration::minutes(SERVED_AFTER_MINUTES))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, sqlx::FromRow)]
pub struct KeptBack {
    pub candidate_id: i64,
    pub lesson_id: i64,
    pub session_id: i64,
    pub family_id: i64,
    pub request_id: i64,
    pub decided_at: DateTime<Utc>,
    pub applied: Option<bool>,
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub reading: Reading,
    pub revision: i32,
    pub available_at: DateTime<Utc>,
    pub writer: String,
    pub source: String,
    pub source_key: String,
    pub turns: Vec<i64>,
    pub lesson_row: Option<serde_json::Value>,
    pub recorded: Option<serde_json::Value>,
    pub asked_model: Option<String>,
    pub asked_chance: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, sqlx::FromRow)]
pub struct Rewrite {
    pub newer: i64,
    pub older: i64,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, sqlx::FromRow)]
pub struct LeftOutCase {
    pub lesson_id: i64,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Basis {
    pub exclusions: Vec<i64>,
    pub reworded: Vec<(i64, i32)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Evidence {
    pub supplies: Vec<Supply>,
    pub receipts: Vec<ReceiptRow>,
    pub kept_back: Vec<KeptBack>,
    pub rewrites: Vec<Rewrite>,
    pub left_out: Vec<LeftOutCase>,
    pub basis: Basis,
}

fn loses_its_opening(prompt: &str) -> bool {
    operator_text(prompt).is_some_and(|text| {
        let opening = text.split("\n\n").next().unwrap_or_default();
        typed_words(opening).is_empty()
    })
}

impl Supply {
    pub fn request_is_lost(&self) -> bool {
        self.inputs_seen().is_none()
            && self.asked_request.is_none()
            && self.prompt.as_deref().is_some_and(loses_its_opening)
    }

    fn query(&self) -> String {
        let context = PromptContext::from_turn(
            self.earlier_ask.as_deref().unwrap_or_default(),
            self.earlier_answer.as_deref().unwrap_or_default(),
        );
        let Some(asked) = self.asked_request.as_deref() else {
            return context.query(self.prompt.as_deref().unwrap_or_default());
        };
        let earlier = context.query("");
        if earlier.is_empty() {
            asked.to_owned()
        } else {
            format!("{earlier}\n{asked}")
        }
    }

    pub fn inputs_seen(&self) -> Option<SelectionInputs> {
        self.recorded.as_ref().and_then(SelectionInputs::from_flat)
    }

    pub fn inputs_rebuilt(&self, record: UseRecord, situation: Option<f64>) -> SelectionInputs {
        let wording = Wording::of(&self.query());
        SelectionInputs {
            prompt_match: self.prompt_match,
            recent_match: self.recent_match,
            situation,
            names_match: wording.names_match(&self.lesson),
            words_match: wording.words_match(&self.lesson),
            record,
            kind: LessonKind::of(&self.kind),
            situational: has_situation(&self.lesson, last_part(&self.project), self.reworded),
            program: self.program,
            chars: u32::try_from(self.lesson.chars().count()).unwrap_or(u32::MAX),
        }
    }
}

#[cfg(test)]
#[path = "recorded_request_tests.rs"]
mod tests;
