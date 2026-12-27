use std::collections::BTreeMap;

use serde_json::{Value, json};
use uuid::Uuid;

use super::ours::fit;
use super::{Answer, DecisionResponse};
use crate::llm::LlmError;
use crate::session_state::actors::Skip;

pub const SKIPPED_PREFIX: &str = "left alone: ";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Asked {
    pub record_id: Option<i64>,
    pub reused_record_id: Option<i64>,
    pub attempt_id: Option<Uuid>,
    pub answers: BTreeMap<String, Answer>,
    pub expected: usize,
    pub error: Option<String>,
    pub this_item_only: bool,
    pub never_fits: bool,
    pub cost_usd: Option<f64>,
}

fn concerns_this_item_only(error: &LlmError) -> bool {
    matches!(
        error,
        LlmError::Schema(_) | LlmError::SessionCapReached { .. }
    )
}

pub(super) fn settled(
    expected: usize,
    record_id: Option<i64>,
    result: Result<DecisionResponse, LlmError>,
) -> Asked {
    match result {
        Ok(response) => answered_by(record_id, expected, response),
        Err(error) => Asked {
            record_id,
            expected,
            this_item_only: concerns_this_item_only(&error),
            never_fits: fit::can_never_fit(&error),
            ..Asked::failed_with(&error.to_string())
        },
    }
}

pub(super) fn answered_by(
    record_id: Option<i64>,
    expected: usize,
    response: DecisionResponse,
) -> Asked {
    Asked {
        record_id,
        answers: response.answers,
        expected,
        cost_usd: response.usage.cost_usd,
        ..Asked::default()
    }
}

impl Asked {
    pub fn skipped(skip: Skip, expected: usize) -> Self {
        Self {
            expected,
            error: Some(format!("{SKIPPED_PREFIX}{}", skip.as_str())),
            ..Self::default()
        }
    }

    pub fn failed_with(error: &str) -> Self {
        Self {
            error: Some(error.to_owned()),
            expected: 1,
            ..Self::default()
        }
    }

    pub fn answered(answers: BTreeMap<String, Answer>) -> Self {
        let expected = answers.len();
        Self {
            answers,
            expected,
            ..Self::default()
        }
    }

    pub fn failed(&self) -> bool {
        self.error.is_some()
            || self.answers.len() < self.expected
            || self.answers.values().any(Answer::is_refusal)
    }

    pub fn next_would_fail(&self) -> bool {
        self.error.is_some() && !self.this_item_only
    }

    pub fn noul(&self, question: &str) -> Option<f64> {
        self.answers.get(question).and_then(Answer::noul)
    }

    pub fn choice(&self, question: &str) -> Option<(&str, f64)> {
        match self.answers.get(question)? {
            Answer::Choice {
                choice,
                probabilities,
                confidence,
            } => {
                let p = probabilities
                    .get(choice)
                    .copied()
                    .or(*confidence)
                    .unwrap_or(1.0);
                Some((choice.as_str(), p))
            }
            _ => None,
        }
    }

    pub fn score(&self, question: &str) -> Option<f64> {
        match self.answers.get(question)? {
            Answer::Score { score, .. } => Some(*score),
            _ => None,
        }
    }

    pub fn composed(&self, verdict: Value) -> Value {
        json!({ "verdict": verdict, "answers": self.answers, "error": self.error })
    }
}
