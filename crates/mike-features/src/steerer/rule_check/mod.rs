pub mod compose;
mod glob;
pub mod questions;
pub mod rules;
pub mod state;

#[cfg(test)]
mod tests;

use serde_json::json;

use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::session_state::actors::{DAY, PEOPLE_AND_SEATS, Policy};
pub use compose::{APPLIES_AT, HOLD_AT, Outcome, WARN_AT, compose};
pub use questions::{POINT, QUESTION_SET};

pub const POLICY: Policy = Policy::new(POINT, PEOPLE_AND_SEATS).within(DAY);
pub use rules::{Rule, TurnTools};
pub use state::TurnInput;

pub const RULES_PER_TURN: usize = 5;

pub struct Checked<'a> {
    pub outcome: Outcome,
    pub rule: &'a Rule,
    pub asked: Asked,
}

pub async fn check<'a>(
    decider: &Decider,
    input: &TurnInput<'_>,
    picked: &[&'a Rule],
    subject: DecisionSubject,
) -> Option<Checked<'a>> {
    if picked.is_empty() {
        return None;
    }
    let asked = decider
        .ask(
            QUESTION_SET,
            state::state(input, picked),
            questions::questions(picked, input.tools.committed),
            subject,
            json!({ "warn_at": WARN_AT, "hold_at": HOLD_AT, "applies_at": APPLIES_AT, "rules_per_turn": RULES_PER_TURN }),
        )
        .await;
    match compose(&asked, picked.len()) {
        Some(outcome) if decider.applies() => {
            let rule = picked.get(outcome.rule).copied()?;
            Some(Checked {
                outcome,
                rule,
                asked,
            })
        }
        other => {
            let score = other.map_or(0.0, |o| o.score());
            decider
                .mark(&asked, asked.composed(json!({ "score": score })), "none")
                .await;
            None
        }
    }
}

pub async fn mark(decider: &Decider, checked: &Checked<'_>, delivered: bool) {
    let applied = if checked.outcome.violated && delivered {
        "warned"
    } else if checked.outcome.held {
        "held"
    } else {
        "none"
    };
    decider
        .mark(
            &checked.asked,
            checked.asked.composed(checked.outcome.json(delivered)),
            applied,
        )
        .await;
}
