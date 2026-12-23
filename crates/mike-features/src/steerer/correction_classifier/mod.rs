pub mod compose;
pub mod injected;
pub mod questions;
pub mod state;

#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::llm::decisions::Question;
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::session_state::actors::{self, DAY, PEOPLE_AND_SEATS, Policy};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::operator_turns::ListTurnsFilter;
pub use compose::{
    CLARIFICATION_AT, CORRECTION_AT, Classified, InterjectionKind, Reading, compose,
};
pub use questions::{INTERJECTION_SET, POINT, QUESTION_SET};

pub const POLICY: Policy = Policy::new(POINT, PEOPLE_AND_SEATS).within(DAY);

pub fn acts(persist: Option<&PersistHandle>, session_db_id: Option<i64>) -> bool {
    session_db_id.is_none_or(|id| actors::decide_cached(persist, &POLICY, id).acts())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterjectionContext {
    pub stage: String,
}

pub struct Message<'a> {
    pub session_db_id: i64,
    pub request_id: i64,
    pub operator_text: &'a str,
    pub prior_turn: &'a str,
    pub interjection: Option<&'a InterjectionContext>,
}

struct Asking {
    set: &'static str,
    state: Value,
    questions: BTreeMap<String, Question>,
}

impl Asking {
    fn of(message: &Message<'_>, typed: &str) -> Self {
        match message.interjection {
            Some(context) => Self {
                set: INTERJECTION_SET,
                state: state::interjection_state(typed, message.prior_turn, &context.stage),
                questions: questions::interjection_questions(),
            },
            None => Self {
                set: QUESTION_SET,
                state: state::state(typed, message.prior_turn),
                questions: questions::questions(),
            },
        }
    }
}

pub async fn classify(decider: &Decider, message: &Message<'_>) -> Reading {
    if injected::is_injected(message.operator_text) {
        return Reading::default();
    }
    let Some(typed) = typed_by_operator(message.operator_text) else {
        return Reading::default();
    };
    let asking = Asking::of(message, &typed);
    let asked = decider
        .ask(
            asking.set,
            asking.state,
            asking.questions,
            DecisionSubject {
                session_id: Some(message.session_db_id),
                request_id: Some(message.request_id),
                ..DecisionSubject::default()
            },
            json!({ "correction_at": CORRECTION_AT, "clarification_at": CLARIFICATION_AT }),
        )
        .await;
    let reading = if decider.applies() {
        Reading::of(&asked)
    } else {
        Reading::default()
    };
    decider
        .mark(
            &asked,
            asked.composed(reading.json(&asked)),
            reading.applied(),
        )
        .await;
    reading
}

pub async fn prior_turn_end(
    persist: &PersistHandle,
    session_db_id: i64,
    before_request_id: i64,
) -> Option<String> {
    let filter = ListTurnsFilter {
        session_db_id: Some(session_db_id),
        limit: 3,
        ..ListTurnsFilter::default()
    };
    let turns = persist.list_turns(&filter).await.ok()?;
    let turn = turns
        .into_iter()
        .find(|t| t.start_request_id < before_request_id)?;
    let answer = persist
        .turn_answers(&[turn.turn_id])
        .await
        .ok()?
        .remove(&turn.turn_id);
    Some(answer.unwrap_or_default())
}

pub async fn store(persist: &PersistHandle, request_id: i64, classified: &Classified) {
    if let Err(error) = persist
        .dossier()
        .set_ask_kind_by_judge(request_id, classified.kind)
        .await
    {
        tracing::warn!(request_id, %error, "correction classifier: ask kind not stored");
    }
}
