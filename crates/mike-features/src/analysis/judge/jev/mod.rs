pub mod compose;
pub mod program_questions;
pub mod questions;
pub mod state;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
pub use compose::{Composed, UNCERTAIN_BELOW, YES, compose, with_correction_from};
pub use questions::{POINT, QUESTION_SET, Shape};
pub use state::TurnFacts;

#[derive(Debug, Clone)]
pub struct JevVerdict {
    pub composed: Composed,
    pub asked: Asked,
    pub local: Option<LocalCorrection>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalCorrection {
    pub model: String,
    pub composed: Composed,
}

impl JevVerdict {
    pub fn live(&self) -> &Composed {
        self.local
            .as_ref()
            .map_or(&self.composed, |local| &local.composed)
    }

    fn json(&self, threshold: f32) -> Value {
        let mut all = self.asked.composed(self.composed.json(threshold));
        if let Some(local) = &self.local {
            all["live"] = local.composed.json(threshold);
            all["live"]["corrected_by"] = Value::from(local.model.as_str());
        }
        all
    }
}

fn subject(facts: &TurnFacts<'_>) -> DecisionSubject {
    DecisionSubject {
        session_id: facts.session_id,
        operator_turn_id: Some(facts.turn_id),
        ..DecisionSubject::default()
    }
}

pub(crate) fn askable(facts: &TurnFacts<'_>) -> bool {
    !facts.assistant_text.trim().is_empty()
}

pub fn question_set(facts: &TurnFacts<'_>) -> &'static str {
    if facts.asked_by_a_program() {
        program_questions::PROGRAM_QUESTION_SET
    } else {
        QUESTION_SET
    }
}

pub fn questions_for(facts: &TurnFacts<'_>, shape: Shape) -> BTreeMap<String, Question> {
    if facts.asked_by_a_program() {
        program_questions::program_questions(shape)
    } else {
        questions::questions(shape)
    }
}

pub fn effective_shape(facts: &TurnFacts<'_>, shape: Shape) -> Shape {
    match shape {
        Shape::TwoAxis { has_next: true } if facts.next_prompt().is_none() => {
            Shape::TwoAxis { has_next: false }
        }
        other => other,
    }
}

pub async fn decide(
    decider: &Decider,
    facts: &TurnFacts<'_>,
    shape: Shape,
    threshold: f32,
) -> Option<JevVerdict> {
    if !askable(facts) {
        return None;
    }
    let shape = effective_shape(facts, shape);
    let with_next = matches!(shape, Shape::TwoAxis { has_next: true });
    let thresholds = json!({
        "yes": YES,
        "uncertain_below": UNCERTAIN_BELOW,
        "confidence_threshold": threshold,
    });
    let asked = decider
        .ask(
            question_set(facts),
            state::state(facts, with_next),
            questions_for(facts, shape),
            subject(facts),
            thresholds,
        )
        .await;
    match compose(&asked, shape) {
        Some(composed) if decider.applies() => Some(JevVerdict {
            composed,
            asked,
            local: None,
        }),
        other => {
            let score = other.as_ref().map_or(0.0, |c| c.confidence);
            decider
                .mark(&asked, asked.composed(json!({ "score": score })), "none")
                .await;
            None
        }
    }
}

pub async fn mark_stored(decider: &Decider, verdict: &JevVerdict, threshold: f32) {
    decider
        .mark(&verdict.asked, verdict.json(threshold), "sent")
        .await;
}
