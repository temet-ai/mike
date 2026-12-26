use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::lesson_cache::assignment::Assignment;
use crate::lesson_cache::supply_hold::supplies;
use crate::session_state::current;
use crate::state_store::{MemoKind, MemoView, Read};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decided {
    Held,
    Sent,
    KeptByFit,
    NotYet,
    NoAnswer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonDecision {
    pub decision: Decided,
    #[serde(default)]
    pub at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignment: Option<Assignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<f64>,
}

pub const ASKED_AGAIN_FROM_A_RISE_OF: f64 = 0.10;

impl LessonDecision {
    pub fn is_overtaken_by(&self, now: Option<f32>) -> bool {
        now.zip(self.near)
            .is_some_and(|(now, then)| f64::from(now) - then >= ASKED_AGAIN_FROM_A_RISE_OF)
    }

    fn answers(&self, asked: Option<&str>) -> bool {
        match (self.decision, asked) {
            (Decided::KeptByFit, _) => false,
            (Decided::Held, _) | (Decided::Sent, None) => true,
            (Decided::NotYet | Decided::NoAnswer, None) => false,
            (_, Some(asked)) => self.asked.as_deref() == Some(asked),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Remembered {
    pub lesson_id: i64,
    pub decision: Decided,
    pub asked: Option<String>,
    pub assignment: Option<Assignment>,
    pub near: Option<f64>,
}

impl Remembered {
    fn into_decision(self) -> LessonDecision {
        LessonDecision {
            decision: self.decision,
            at: Some(Utc::now()),
            asked: self.asked,
            assignment: self.assignment,
            near: self.near,
        }
    }
}

static DECIDED: MemoView<LessonDecision> = MemoView::new(MemoKind::LessonDecided);
static ONE_DRAW_AT_A_TIME: Mutex<()> = Mutex::new(());

pub fn context_of(session: &str) -> i64 {
    current::current(session).map_or(0, |row| row.id)
}

pub fn of_topic(lesson_id: i64) -> i64 {
    -lesson_id
}

fn subkey(context: i64, lesson_id: i64) -> String {
    format!("{context}:{lesson_id}")
}

pub fn found_in(
    session: &str,
    context: i64,
    lesson_id: i64,
    asked: Option<&str>,
) -> Option<LessonDecision> {
    let Read::Known(Some(found)) = DECIDED.get(session, &subkey(context, lesson_id)) else {
        return None;
    };
    let counts = found.answers(asked) && !used_up(&found, session, lesson_id);
    counts.then(|| (*found).clone())
}

pub fn is_kept_by_a_fit(session: &str, context: i64, lesson_id: i64) -> bool {
    let found = DECIDED.get(session, &subkey(context, lesson_id));
    matches!(found, Read::Known(Some(found)) if found.decision == Decided::KeptByFit)
}

pub fn hold(session: &str, lesson_id: i64) -> Option<LessonDecision> {
    found_in(session, context_of(session), lesson_id, None)
        .filter(|found| found.decision == Decided::Held)
}

pub fn decision_in(
    session: &str,
    context: i64,
    lesson_id: i64,
    asked: Option<&str>,
) -> Option<Decided> {
    found_in(session, context, lesson_id, asked).map(|found| found.decision)
}

fn step_key(context: i64, lesson_id: i64) -> String {
    format!("step:{context}:{lesson_id}")
}

pub fn at_step(
    session: &str,
    context: i64,
    lesson_id: i64,
    question: &str,
) -> Option<LessonDecision> {
    let Read::Known(Some(found)) = DECIDED.get(session, &step_key(context, lesson_id)) else {
        return None;
    };
    let is_the_same_question = found.asked.as_deref() == Some(question);
    let counts = is_the_same_question && !used_up(&found, session, lesson_id);
    counts.then(|| (*found).clone())
}

pub fn remember_at_step(
    session: &str,
    context: i64,
    decisions: impl IntoIterator<Item = Remembered>,
) {
    for decided in decisions {
        DECIDED.put(
            session,
            &step_key(context, decided.lesson_id),
            decided.into_decision(),
            None,
        );
    }
}

fn draw_key(context: i64, lesson_id: i64) -> String {
    format!("step_draw:{context}:{lesson_id}")
}

pub fn enter_the_step_draw(
    session: &str,
    context: i64,
    lessons: impl IntoIterator<Item = i64>,
) -> Vec<i64> {
    let _guard = ONE_DRAW_AT_A_TIME
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let is_new = |id: &i64| {
        let drawn = DECIDED.get(session, &draw_key(context, *id));
        matches!(drawn, Read::Known(None))
    };
    let entered: Vec<i64> = lessons.into_iter().filter(is_new).collect();
    for lesson_id in &entered {
        let held = Remembered {
            lesson_id: *lesson_id,
            decision: Decided::Held,
            asked: None,
            assignment: None,
            near: None,
        };
        DECIDED.put(
            session,
            &draw_key(context, *lesson_id),
            held.into_decision(),
            None,
        );
    }
    entered
}

fn used_up(decision: &LessonDecision, session: &str, lesson_id: i64) -> bool {
    decision.decision == Decided::Sent
        && supplies(session).lesson_supplied_at(lesson_id) > decision.at
}

pub fn decision(session: &str, lesson_id: i64) -> Option<Decided> {
    decision_in(session, context_of(session), lesson_id, None)
}

pub fn remember(session: &str, context: i64, decisions: impl IntoIterator<Item = Remembered>) {
    for decided in decisions {
        DECIDED.put(
            session,
            &subkey(context, decided.lesson_id),
            decided.into_decision(),
            None,
        );
    }
}
