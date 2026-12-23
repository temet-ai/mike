use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::lesson_cache::InjectableLesson;
use crate::lesson_cache::match_on::clearly_higher;
use crate::lesson_cache::scores::chosen_score;
use crate::session_state::current;
use crate::state_store::{MemoKind, MemoView};
use crate::store::models::RequestId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decided {
    Held,
    Sent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonDecision {
    pub decision: Decided,
    #[serde(default)]
    pub turn: Option<u64>,
    #[serde(default)]
    pub relevance: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct Moment {
    pub turn: Option<u64>,
    pub relevance: HashMap<i64, f32>,
}

impl Moment {
    pub fn of(session: &str, turn: Option<RequestId>, chosen: &[&InjectableLesson]) -> Self {
        let relevance = chosen
            .iter()
            .filter_map(|lesson| Some((lesson.id, chosen_score(session, lesson.id)? as f32)))
            .collect();
        Self {
            turn: turn.map(RequestId::as_u64),
            relevance,
        }
    }
}

static DECIDED: MemoView<LessonDecision> = MemoView::new(MemoKind::LessonDecided);

pub fn context_of(session: &str) -> i64 {
    current::current(session).map_or(0, |row| row.id)
}

fn subkey(context: i64, lesson_id: i64) -> String {
    format!("{context}:{lesson_id}")
}

fn found(session: &str, context: i64, lesson_id: i64) -> Option<Arc<LessonDecision>> {
    DECIDED
        .get(session, &subkey(context, lesson_id))
        .known()
        .flatten()
}

pub fn sent_in_turn(session: &str, lesson_id: i64, turn: Option<RequestId>) -> bool {
    let turn = turn.map(RequestId::as_u64);
    turn.is_some()
        && found(session, context_of(session), lesson_id)
            .is_some_and(|found| found.decision == Decided::Sent && found.turn == turn)
}

pub fn held_at(session: &str, lesson_id: i64) -> Option<f32> {
    let found = found(session, context_of(session), lesson_id)?;
    (found.decision == Decided::Held).then(|| found.relevance.unwrap_or(f32::INFINITY))
}

pub fn decision_now(
    session: &str,
    context: i64,
    (lesson_id, relevance): (i64, Option<f32>),
) -> Option<Decided> {
    let found = found(session, context, lesson_id)?;
    let asked_again = found.decision == Decided::Held
        && relevance
            .zip(found.relevance)
            .is_some_and(|(now, then)| clearly_higher(now, then));
    (!asked_again).then_some(found.decision)
}

pub fn decision(session: &str, lesson_id: i64) -> Option<Decided> {
    found(session, context_of(session), lesson_id).map(|found| found.decision)
}

pub fn remember(session: &str, context: i64, moment: &Moment, (sent, held): (&[i64], &[i64])) {
    for (ids, decision) in [(sent, Decided::Sent), (held, Decided::Held)] {
        for id in ids {
            DECIDED.put(
                session,
                &subkey(context, *id),
                LessonDecision {
                    decision,
                    turn: moment.turn,
                    relevance: moment.relevance.get(id).copied(),
                },
                None,
            );
        }
    }
}
