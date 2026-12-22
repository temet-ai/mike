pub mod questions;
pub mod state;

#[cfg(test)]
mod tests;

use serde_json::{Value, json};

use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::session_state::actors::{DAY, PEOPLE_AND_SEATS, Policy};
pub use questions::{ABOUT_AT, POINT, QUESTION_SET};

pub const POLICY: Policy = Policy::new(POINT, PEOPLE_AND_SEATS).within(DAY);
pub use state::NoteInput;

#[derive(Debug, Clone, PartialEq)]
pub struct Gated {
    pub about: f64,
    pub send: bool,
}

impl Gated {
    fn json(&self) -> Value {
        json!({
            "kind": "rule",
            "about": self.about,
            "send": self.send,
            "about_at": ABOUT_AT,
        })
    }
}

pub fn compose(asked: &Asked) -> Option<Gated> {
    if asked.failed() {
        return None;
    }
    let about = asked.noul(questions::ABOUT)?;
    Some(Gated {
        about,
        send: about >= ABOUT_AT,
    })
}

pub async fn admits(
    decider: Option<&Decider>,
    input: &NoteInput<'_>,
    subject: DecisionSubject,
) -> bool {
    let Some(decider) = decider else {
        return true;
    };
    let asked = decider
        .ask(
            QUESTION_SET,
            state::state(input),
            questions::questions(),
            subject,
            json!({ "about_at": ABOUT_AT }),
        )
        .await;
    let gated = compose(&asked);
    let send = !decider.applies() || gated.as_ref().is_none_or(|g| g.send);
    let verdict = gated.map_or(json!({ "send": true }), |g| g.json());
    decider
        .mark(
            &asked,
            asked.composed(verdict),
            if send { "sent" } else { "held" },
        )
        .await;
    send
}
