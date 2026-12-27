use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::CallUsage;
use super::LlmError;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DecisionRequest {
    pub model: String,
    pub state: Value,
    pub questions: BTreeMap<String, Question>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoulCriteria {
    #[serde(rename = "true")]
    pub yes: String,
    #[serde(rename = "false")]
    pub no: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Question {
    Noul {
        instructions: String,
        criteria: NoulCriteria,
    },
    Choice {
        instructions: String,
        criteria: BTreeMap<String, String>,
    },
    Score {
        instructions: String,
        criteria: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    Noul {
        noul: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confidence: Option<f64>,
    },
    Choice {
        choice: String,
        #[serde(default)]
        probabilities: BTreeMap<String, f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confidence: Option<f64>,
    },
    Score {
        score: f64,
        #[serde(default)]
        probabilities: BTreeMap<String, f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confidence: Option<f64>,
    },
    Refusal,
}

impl Answer {
    pub fn noul(&self) -> Option<f64> {
        match self {
            Self::Noul { noul, .. } => Some(*noul),
            _ => None,
        }
    }

    pub fn is_refusal(&self) -> bool {
        matches!(self, Self::Refusal)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecisionResponse {
    pub model: String,
    pub answers: BTreeMap<String, Answer>,
    pub usage: CallUsage,
}

#[derive(Debug)]
pub struct DecisionOutcome {
    pub record_id: Option<i64>,
    pub result: Result<DecisionResponse, LlmError>,
}

impl DecisionResponse {
    pub fn noul(&self, question: &str) -> Option<f64> {
        self.answers.get(question).and_then(Answer::noul)
    }
}

fn schema_error(message: String) -> LlmError {
    LlmError::Schema(<serde_json::Error as serde::de::Error>::custom(message))
}

#[derive(Clone, Copy)]
pub struct DecisionStore<'a>(pub &'a crate::store::persistence::PersistHandle);

pub fn store(persist: &crate::store::persistence::PersistHandle) -> DecisionStore<'_> {
    DecisionStore(persist)
}

pub mod ambient;
pub mod ask_of_record;
mod asked;
pub mod asked_for;
pub mod breaker;
pub mod calls_today;
pub mod deferred;
pub mod env;
pub mod export;
mod fitted;
pub mod fleet_counts;
pub mod learning;
pub mod likeness;
pub mod local_answers;
pub mod loop_store;
pub mod moves;
pub mod operator_text;
pub mod ours;
pub mod outcome_sync;
mod outcome_sync_anchor;
mod outcome_sync_events;
pub mod point;
pub mod proposal_queue;
pub mod proposal_said;
pub mod record;
mod recorded;
pub mod registry;
pub mod remembered;
pub mod reuse;
pub mod said;
pub mod seen;
pub mod text;
pub mod this_answer;
pub mod trace;
#[cfg(any(test, feature = "test-seams"))]
pub mod typed_stub;
pub mod view;
pub mod weekly;

pub use trace::by_default;

#[cfg(test)]
mod deferred_tests;
#[cfg(test)]
mod fitted_tests;
#[cfg(test)]
mod label_doc_tests;
#[cfg(test)]
mod operator_text_tests;
#[cfg(test)]
mod outcome_sync_anchor_tests;
#[cfg(test)]
mod outcome_sync_events_tests;
#[cfg(test)]
mod outcome_sync_fleet_tests;
#[cfg(test)]
mod outcome_sync_operator_tests;
#[cfg(test)]
mod outcome_sync_recall_tests;
#[cfg(test)]
mod outcome_sync_retired_tests;
#[cfg(test)]
mod outcome_sync_stop_tests;
#[cfg(test)]
mod outcome_sync_supply_tests;
#[cfg(test)]
mod outcome_sync_support_tests;
#[cfg(test)]
mod outcome_sync_tests;
#[cfg(test)]
mod outcome_sync_usage_tests;
#[cfg(test)]
mod outcome_unproven_tests;
#[cfg(test)]
mod outcome_writer_tests;
#[cfg(test)]
mod retention_tests;
#[cfg(test)]
mod review_outcome_tests;
#[cfg(test)]
mod tests;
