use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::session_state::current;
use crate::state_store::{MemoKind, MemoView};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decided {
    Held,
    Sent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonDecision {
    pub decision: Decided,
    #[serde(default)]
    pub turn: String,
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

pub fn decision_in(session: &str, context: i64, lesson_id: i64) -> Option<Decided> {
    found(session, context, lesson_id).map(|found| found.decision)
}

pub fn sent_for_turn(session: &str, lesson_id: i64, turn: &str) -> bool {
    !turn.is_empty()
        && found(session, context_of(session), lesson_id)
            .is_some_and(|found| found.decision == Decided::Sent && found.turn == turn)
}

pub fn decision(session: &str, lesson_id: i64) -> Option<Decided> {
    decision_in(session, context_of(session), lesson_id)
}

pub fn remember(session: &str, context: i64, turn: &str, (sent, held): (&[i64], &[i64])) {
    for (ids, decision) in [(sent, Decided::Sent), (held, Decided::Held)] {
        for id in ids {
            DECIDED.put(
                session,
                &subkey(context, *id),
                LessonDecision {
                    decision,
                    turn: turn.to_owned(),
                },
                None,
            );
        }
    }
}
