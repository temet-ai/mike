mod application;
mod backfill;
pub mod by_default;
mod draft;
mod entry;
pub mod keys;
mod receipts;
mod routes;
mod store;
mod writer;

#[cfg(test)]
mod again_tests;
#[cfg(test)]
mod backfill_tests;
#[cfg(test)]
mod by_default_tests;
#[cfg(test)]
mod evidence_tests;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod lesson_tests;
#[cfg(test)]
mod receipts_tests;
#[cfg(test)]
mod replayed_tests;
#[cfg(test)]
mod reuse_tests;
#[cfg(test)]
mod route_tests;
#[cfg(test)]
mod withdrawn_tests;
#[cfg(test)]
mod writer_tests;

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

pub use application::ItemEffect;
pub use backfill::{BackfillPass, CatchUp, catch_up, fill_from_records};
pub use by_default::AnsweredHere;
pub(super) use draft::Draft;
pub(super) use entry::{AnswerRow, Asking, Decided, Maker, answer_row};
pub use receipts::{
    Delivery, Observation, Seen, confirm, confirm_sent_lessons, observe, observe_lessons,
};
pub(super) use routes::{came_to, skipped};
pub use store::withdraw_texts;
pub use writer::{passed_over, settled, settled_within, waiting};

use super::Answer;

pub const LEARNING: &str = "_learning";

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Trace {
    pub subject_key: Option<String>,
    pub group_key: Option<String>,
    pub trigger: Option<&'static str>,
    pub known_until: Option<DateTime<Utc>>,
    pub parent: Option<Uuid>,
    pub client: Option<String>,
    pub role: Option<String>,
    pub items: BTreeMap<String, ItemTrace>,
    pub left_out: Vec<LeftOut>,
    pub sources: Vec<SourceRef>,
    pub missing: Vec<String>,
    pub cut: Vec<String>,
    pub feature_version: Option<String>,
    pub encoder: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ItemTrace {
    pub item_key: String,
    pub revision: Option<String>,
    pub session_id: Option<i64>,
    pub operator_turn_id: Option<i64>,
    pub request_id: Option<i64>,
    pub group_key: Option<String>,
}

impl ItemTrace {
    pub fn of(item_key: impl Into<String>) -> Self {
        Self {
            item_key: item_key.into(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LeftOut {
    pub question_key: String,
    pub item: ItemTrace,
    pub by: &'static str,
    pub score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceRef {
    pub kind: &'static str,
    pub id: String,
    pub revision: Option<String>,
    pub happened_at: Option<DateTime<Utc>>,
    pub available_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ByRule {
    pub rule: &'static str,
    pub answers: BTreeMap<String, Answer>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ByFit {
    pub artifact_id: Option<i64>,
    pub digest: String,
    pub answers: BTreeMap<String, Answer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotAsked {
    NoCandidates(&'static str),
    EvidenceMissing(&'static str),
}

pub(super) fn take_features(state: &mut Value) -> Value {
    state
        .as_object_mut()
        .and_then(|facts| facts.remove(LEARNING))
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()))
}
