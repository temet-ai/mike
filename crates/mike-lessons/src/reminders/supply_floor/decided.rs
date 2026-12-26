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
    NotYet,
    NoAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LessonDecision {
    pub decision: Decided,
    #[serde(default)]
    pub at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
}

impl LessonDecision {
    fn answers(&self, asked: Option<&str>) -> bool {
        match (self.decision, asked) {
            (Decided::Held, _) | (Decided::Sent, None) => true,
            (Decided::NotYet | Decided::NoAnswer, None) => false,
            (_, Some(asked)) => self.asked.as_deref() == Some(asked),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    pub lesson_id: i64,
    pub decision: Decided,
    pub asked: Option<String>,
}

static DECIDED: MemoView<LessonDecision> = MemoView::new(MemoKind::LessonDecided);

pub fn context_of(session: &str) -> i64 {
    current::current(session).map_or(0, |row| row.id)
}

pub fn of_topic(lesson_id: i64) -> i64 {
    -lesson_id
}

fn subkey(context: i64, lesson_id: i64) -> String {
    format!("{context}:{lesson_id}")
}

pub fn decision_in(
    session: &str,
    context: i64,
    lesson_id: i64,
    asked: Option<&str>,
) -> Option<Decided> {
    let Read::Known(Some(found)) = DECIDED.get(session, &subkey(context, lesson_id)) else {
        return None;
    };
    let counts = found.answers(asked) && !used_up(&found, session, lesson_id);
    counts.then_some(found.decision)
}

fn used_up(decision: &LessonDecision, session: &str, lesson_id: i64) -> bool {
    decision.decision == Decided::Sent
        && supplies(session).lesson_supplied_at(lesson_id) > decision.at
}

pub fn decision(session: &str, lesson_id: i64) -> Option<Decided> {
    decision_in(session, context_of(session), lesson_id, None)
}

pub fn remember(session: &str, context: i64, decisions: impl IntoIterator<Item = Remembered>) {
    for Remembered {
        lesson_id,
        decision,
        asked,
    } in decisions
    {
        DECIDED.put(
            session,
            &subkey(context, lesson_id),
            LessonDecision {
                decision,
                at: Some(Utc::now()),
                asked,
            },
            None,
        );
    }
}
