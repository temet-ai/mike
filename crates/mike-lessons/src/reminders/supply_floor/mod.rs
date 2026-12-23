mod background;
pub mod compose;
pub mod decided;
pub mod questions;
pub mod rows;
pub mod state;

#[cfg(test)]
#[path = "actor_tests.rs"]
mod actor_tests;
#[cfg(test)]
pub mod rows_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use serde_json::json;

use crate::lesson_delivery::prompt_context::PromptContext;
use crate::llm::decisions::deferred::Unrecorded;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::text::head_chars;
use crate::session_state::actors::{self, Decision, PEOPLE_SEATS_AND_CODEX, Policy};
use crate::state_store::{REQUEST_PRIME_BUDGET, prime_session};
use crate::store::models::RequestId;
pub use compose::{FLOOR, Supply, compose};
use decided::{Decided, Moment};
pub use questions::{POINT, QUESTION_SET};

const STEP_CHARS: usize = 600;

pub static POLICY: Policy = Policy::new(POINT, PEOPLE_SEATS_AND_CODEX);

pub fn is_held(session: &str, lesson_id: i64) -> bool {
    decided::decision(session, lesson_id) == Some(Decided::Held)
}

#[derive(Default)]
pub struct Context<'a> {
    pub session: &'a str,
    pub request_id: i64,
    pub text: &'a str,
    pub earlier: PromptContext,
    pub defer: bool,
    pub moment: Moment,
}

impl<'a> Context<'a> {
    pub fn for_request(session: &'a str, request_id: RequestId, text: &'a str) -> Self {
        Self {
            session,
            request_id: i64::try_from(request_id.as_u64()).unwrap_or(0),
            text,
            earlier: PromptContext::default(),
            defer: true,
            moment: Moment::default(),
        }
    }

    pub fn at(self, moment: Moment) -> Self {
        Self { moment, ..self }
    }
}

pub fn task_and_step(task: &str, step: &str) -> String {
    if step.is_empty() {
        return task.to_owned();
    }
    let step = head_chars(step, STEP_CHARS);
    format!("{task}\n\nThe assistant is now doing this:\n{step}")
}

pub fn held_at(
    session: &str,
    lessons: &[&crate::lesson_cache::InjectableLesson],
) -> HashMap<i64, f32> {
    lessons
        .iter()
        .filter_map(|lesson| Some((lesson.id, decided::held_at(session, lesson.id)?)))
        .collect()
}

pub fn approved_in_turn<'a>(
    session: &str,
    turn: Option<RequestId>,
    lessons: &[&'a crate::lesson_cache::InjectableLesson],
) -> Vec<&'a crate::lesson_cache::InjectableLesson> {
    lessons
        .iter()
        .copied()
        .filter(|lesson| decided::sent_in_turn(session, lesson.id, turn))
        .collect()
}

fn session_db_id(decider: &Decider, session: &str) -> Option<i64> {
    let uuid = uuid::Uuid::parse_str(session).ok()?;
    decider.persist().id_cache.session(&uuid)
}

#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub id: i64,
    pub kind: &'a str,
    pub text: &'a str,
}

pub async fn keep_above_floor<'a>(
    decider: &Decider,
    context: &Context<'_>,
    selected: Vec<&'a crate::lesson_cache::InjectableLesson>,
) -> Vec<&'a crate::lesson_cache::InjectableLesson> {
    let asked: Vec<Candidate<'_>> = selected
        .iter()
        .map(|l| Candidate {
            id: l.id,
            kind: &l.kind,
            text: &l.text,
        })
        .collect();
    let kept = apply(decider, context, &asked).await;
    selected
        .into_iter()
        .filter(|l| kept.contains(&l.id))
        .collect()
}

struct Sorted<'a> {
    sent: Vec<i64>,
    fresh: Vec<Candidate<'a>>,
}

fn sort_decided<'a>(
    context: &Context<'_>,
    context_id: i64,
    lessons: &[Candidate<'a>],
) -> Sorted<'a> {
    let mut sorted = Sorted {
        sent: Vec::new(),
        fresh: Vec::new(),
    };
    for lesson in lessons {
        let relevance = context.moment.relevance.get(&lesson.id).copied();
        match decided::decision_now(context.session, context_id, (lesson.id, relevance)) {
            Some(Decided::Sent) => sorted.sent.push(lesson.id),
            Some(Decided::Held) => {}
            None => sorted.fresh.push(*lesson),
        }
    }
    sorted
}

pub async fn apply(
    decider: &Decider,
    context: &Context<'_>,
    lessons: &[Candidate<'_>],
) -> Vec<i64> {
    if lessons.is_empty() {
        return Vec::new();
    }
    let _primed = prime_session(context.session, REQUEST_PRIME_BUDGET).await;
    let session_id = session_db_id(decider, context.session);
    let context_id = decided::context_of(context.session);
    let sorted = sort_decided(context, context_id, lessons);
    if sorted.fresh.is_empty() {
        return in_order(lessons, &sorted.sent);
    }
    if context.defer {
        background::schedule(decider, context, context_id, &sorted.fresh);
        return in_order(lessons, &sorted.sent);
    }
    let session_id = match session_id {
        Some(id) => Some(id),
        None => decider
            .persist()
            .resolve_session_db_id(context.session)
            .await
            .ok()
            .flatten(),
    };
    let acts = match session_id {
        Some(id) => {
            actors::calls::decide_current(decider.persist(), &POLICY, id).await == Decision::Act
        }
        None => false,
    };
    if !acts {
        return in_order(lessons, &sorted.sent);
    }
    let mut kept = sorted.sent;
    let asked = Asking {
        session_id,
        context_id,
        lessons: &sorted.fresh,
    };
    kept.extend(ask(decider, context, &asked).await);
    in_order(lessons, &kept)
}

fn in_order(lessons: &[Candidate<'_>], kept: &[i64]) -> Vec<i64> {
    lessons
        .iter()
        .map(|lesson| lesson.id)
        .filter(|id| kept.contains(id))
        .collect()
}

struct Asking<'a, 'b> {
    session_id: Option<i64>,
    context_id: i64,
    lessons: &'a [Candidate<'b>],
}

async fn ask(decider: &Decider, context: &Context<'_>, asking: &Asking<'_, '_>) -> Vec<i64> {
    let ids: Vec<i64> = asking.lessons.iter().map(|l| l.id).collect();
    let subject = DecisionSubject {
        request_id: Some(context.request_id),
        session_id: asking.session_id,
        ..DecisionSubject::default()
    };
    let (asked, pending) = decider
        .ask_unrecorded(
            QUESTION_SET,
            state::state(context.text, &context.earlier, asking.lessons),
            questions::questions(asking.lessons),
            subject,
            json!({ "floor": FLOOR }),
        )
        .await;
    let (kept, composed, applied) = match compose(&asked, &ids) {
        Some(supply) if decider.applies() => {
            decided::remember(
                context.session,
                asking.context_id,
                &context.moment,
                (&supply.keep, &supply.hold),
            );
            let applied = if supply.hold.is_empty() {
                "sent"
            } else {
                "held"
            };
            (supply.keep.clone(), asked.composed(supply.json()), applied)
        }
        other => {
            let score = other.map_or(0.0, |s| s.score);
            (ids, asked.composed(json!({ "score": score })), "none")
        }
    };
    record_later(pending, composed, applied);
    kept
}

fn record_later(pending: Option<Unrecorded>, composed: serde_json::Value, applied: &'static str) {
    let Some(pending) = pending else {
        return;
    };
    tokio::spawn(async move {
        pending.record(composed, applied).await;
    });
}
