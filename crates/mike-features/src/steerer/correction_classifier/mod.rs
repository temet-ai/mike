pub mod compose;
pub mod injected;
pub mod link;
pub mod questions;
pub mod state;

#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::analysis::exchange::{Exchange, sources, turns_around};
use crate::llm::decisions::Question;
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::llm::decisions::ours::fit;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{NotAsked, Trace, keys::message_key};
use crate::session_state::actors::{self, DAY, PEOPLE_AND_SEATS, Policy};
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::reply_links;
pub use crate::store::persistence::reply_links::Said;
use crate::store::persistence::{PersistError, PersistHandle};
pub use compose::{
    CLARIFICATION_AT, CORRECTION_AT, Classified, InterjectionKind, Reading, STAGE_CORRECTION_AT,
    compose,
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
    pub exchange: &'a Exchange,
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
                state: state::interjection_state(typed, message.exchange, &context.stage),
                questions: interjection_questions(message.exchange),
            },
            None => Self {
                set: QUESTION_SET,
                state: state::state(typed, message.exchange),
                questions: questions::questions(),
            },
        }
    }
}

fn interjection_questions(exchange: &Exchange) -> BTreeMap<String, Question> {
    let mut asked = questions::interjection_questions();
    if exchange.turn_id == 0 {
        asked.remove(questions::CORRECTS);
    }
    asked
}

pub fn typed(text: &str) -> Option<String> {
    if injected::is_injected(text) {
        return None;
    }
    typed_by_operator(text)
}

fn subject(message: &Message<'_>) -> DecisionSubject {
    let request_id = Some(message.request_id);
    let operator_turn_id = Some(message.exchange.turn_id).filter(|turn| *turn > 0);
    let stage = message.interjection.map(|context| context.stage.as_str());
    DecisionSubject {
        session_id: Some(message.session_db_id),
        request_id,
        operator_turn_id,
        trace: Trace {
            subject_key: message_key(request_id, operator_turn_id, stage),
            sources: sources(
                operator_turn_id
                    .into_iter()
                    .chain(turns_around(&message.exchange.turn())),
            ),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

pub fn refused_for_its_length(message: &Message<'_>) -> Option<String> {
    let typed = typed(message.operator_text)?;
    let state = Asking::of(message, &typed).state;
    let most = *fit::tries(POINT, fit::sheet_chars(POINT)).first()?;
    fit::refuse_to_cut(POINT, &state, most)
        .err()
        .map(|refusal| refusal.to_string())
}

pub async fn classify(decider: &Decider, message: &Message<'_>) -> Reading {
    let Some(typed) = typed(message.operator_text) else {
        return Reading::default();
    };
    let asking = Asking::of(message, &typed);
    let asked = decider
        .ask(
            asking.set,
            asking.state,
            asking.questions,
            subject(message),
            json!({ "correction_at": CORRECTION_AT, "clarification_at": CLARIFICATION_AT }),
        )
        .await;
    let reading = if decider.applies() {
        Reading::of(&asked).held_while_open(message.exchange.is_open)
    } else {
        Reading::default()
    };
    decider
        .mark_items(
            &asked,
            asked.composed(reading.json(&asked)),
            reading.applied(),
            &reading.effects(&asked, message.request_id),
        )
        .await;
    reading
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answers {
    Turn(Box<Exchange>),
    NoTurn,
    Unclear,
}

impl Answers {
    pub fn exchange(self) -> Option<Exchange> {
        match self {
            Self::Turn(exchange) => Some(*exchange),
            Self::NoTurn | Self::Unclear => None,
        }
    }
}

pub async fn turn_the_message_answers(persist: &PersistHandle, said: Said<'_>) -> Answers {
    match linked(persist, said).await {
        Ok(answers) => answers,
        Err(error) => {
            tracing::warn!(request_id = said.message_id, %error, "correction classifier: the turn a message answers was not read");
            Answers::Unclear
        }
    }
}

async fn in_force(
    persist: &PersistHandle,
    said: Said<'_>,
) -> Result<Option<reply_links::InForce>, PersistError> {
    let dossier = persist.dossier();
    let kept = dossier.links_in_force(&[said.session_id]).await?;
    if let Some(link) = kept.get(&said.message_id) {
        return Ok(Some(*link));
    }
    let read = dossier.read_links(&[said]).await?;
    Ok(read.get(&said.message_id).map(|link| reply_links::InForce {
        answers: link.turn_id().map_or(
            reply_links::Answers::NobodyKnows,
            reply_links::Answers::Turn,
        ),
        is_open: link.is_open(),
        changed_at: None,
    }))
}

async fn linked(persist: &PersistHandle, said: Said<'_>) -> Result<Answers, PersistError> {
    let dossier = persist.dossier();
    let Some(link) = in_force(persist, said).await? else {
        return Ok(Answers::NoTurn);
    };
    let turn = match link.answers {
        reply_links::Answers::Turn(turn) => turn,
        reply_links::Answers::Neither => return Ok(Answers::NoTurn),
        reply_links::Answers::NobodyKnows => return Ok(Answers::Unclear),
    };
    let mut exchanges = dossier.exchanges(&[(turn, Some(said.message_id))]).await?;
    Ok(exchanges
        .remove(&turn)
        .map_or(Answers::NoTurn, |mut exchange| {
            exchange.is_open = link.is_open;
            exchange.may_overlap = link.is_open;
            Answers::Turn(Box::new(exchange))
        }))
}

pub fn left_open(decider: &Decider, said: Said<'_>) {
    let Some(typed) = typed(said.text) else {
        return;
    };
    decider.not_asked(
        QUESTION_SET,
        &json!({ "operator_next_message": typed }),
        &DecisionSubject {
            session_id: Some(said.session_id),
            request_id: Some(said.message_id),
            ..DecisionSubject::default()
        },
        NotAsked::EvidenceMissing("the message quotes more than one earlier answer"),
    );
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
