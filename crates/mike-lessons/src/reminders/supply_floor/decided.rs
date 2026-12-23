use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::lesson_cache::supply_hold::supplies;
use crate::session_state::current;
use crate::state_store::{MemoKind, MemoView, Read};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decided {
    Held,
    Sent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonDecision {
    pub decision: Decided,
    #[serde(default)]
    pub at: Option<DateTime<Utc>>,
}

static DECIDED: MemoView<LessonDecision> = MemoView::new(MemoKind::LessonDecided);

pub fn context_of(session: &str) -> i64 {
    current::current(session).map_or(0, |row| row.id)
}

fn subkey(context: i64, lesson_id: i64) -> String {
    format!("{context}:{lesson_id}")
}

pub fn decision_in(session: &str, context: i64, lesson_id: i64) -> Option<Decided> {
    match DECIDED.get(session, &subkey(context, lesson_id)) {
        Read::Known(Some(found)) if !used_up(&found, session, lesson_id) => Some(found.decision),
        Read::Known(_) | Read::Unknown => None,
    }
}

fn used_up(decision: &LessonDecision, session: &str, lesson_id: i64) -> bool {
    decision.decision == Decided::Sent
        && supplies(session).lesson_supplied_at(lesson_id) > decision.at
}

pub fn decision(session: &str, lesson_id: i64) -> Option<Decided> {
    decision_in(session, context_of(session), lesson_id)
}

pub fn remember(session: &str, context: i64, sent: &[i64], held: &[i64]) {
    for (ids, decision) in [(sent, Decided::Sent), (held, Decided::Held)] {
        for id in ids {
            DECIDED.put(
                session,
                &subkey(context, *id),
                LessonDecision {
                    decision,
                    at: Some(Utc::now()),
                },
                None,
            );
        }
    }
}
