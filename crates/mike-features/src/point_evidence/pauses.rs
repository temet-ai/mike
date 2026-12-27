use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::FromRow;

use super::examples::{Case, ON_RETURN, SCORED, SHARE_NAMED, Source, WENT_ON_ALONE};
use super::said_later;
use crate::judge_worker::session_poll::jev::exchanges::Exchange;
use crate::judge_worker::session_poll::jev::questions::{OUTCOME, QUALITY, questions};
use crate::judge_worker::session_poll::jev::{
    QUESTION_SET, WholeSession, numbers_of, state, subject_key,
};
use crate::llm::decisions::learning::reading::THIS_QUESTION;
use crate::llm::decisions::learning::{
    NewExample, digest_of, made_from, origin_read, origin_there,
};

const MOST_TEXT: usize = 28_000;
const IN_PROGRESS: &str = "in_progress";

#[derive(Debug, Clone, FromRow)]
pub struct PauseRow {
    pub session_id: i64,
    pub decided_at: DateTime<Utc>,
    pub next_turn_id: i64,
    pub next_at: DateTime<Utc>,
    pub next_closed_at: Option<DateTime<Utc>>,
    pub next_message: String,
    pub by_the_operator: bool,
    pub group_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    source: Source,
    question: &'static str,
    target: String,
}

fn asks_in(exchanges: &[Exchange]) -> usize {
    exchanges.iter().filter(|exchange| exchange.asks()).count()
}

pub(super) fn is_whole(whole: &WholeSession) -> bool {
    whole.ledger.is_some() && whole.exchanges.last().is_some_and(|last| last.closed)
}

pub fn may_settle(row: &PauseRow) -> bool {
    let said = &row.next_message;
    !row.by_the_operator
        || said_later::about_the_work(said).is_some()
        || said_later::score_given(said).is_some()
}

fn shown_by(row: &PauseRow, asks: usize) -> Vec<Shown> {
    let shown = |source, question, target: &str| Shown {
        source,
        question,
        target: target.to_owned(),
    };
    if !row.by_the_operator {
        return vec![shown(WENT_ON_ALONE, OUTCOME, IN_PROGRESS)];
    }
    let said = &row.next_message;
    let outcome = said_later::about_the_work(said)
        .filter(|verdict| verdict.holds_for(asks))
        .map(|verdict| shown(ON_RETURN, OUTCOME, verdict.outcome));
    let score = said_later::score_given(said).map(|level| shown(SCORED, QUALITY, &level));
    let share = said_later::share_done(said).map(|level| shown(SHARE_NAMED, QUALITY, level));
    outcome.into_iter().chain(score.or(share)).collect()
}

fn origins(row: &PauseRow, exchanges: &[Exchange]) -> Vec<Value> {
    let mut origins = vec![origin_there("session", row.session_id)];
    for exchange in exchanges {
        origins.push(if exchange.asks() {
            origin_read("turn", exchange.turn_id, &exchange.message)
        } else {
            origin_there("turn", exchange.turn_id)
        });
        if let Some(reply) = &exchange.closing_reply {
            origins.push(origin_read("turn_answer", exchange.turn_id, reply));
        }
    }
    origins.push(if row.by_the_operator {
        origin_read("turn", row.next_turn_id, &row.next_message)
    } else {
        origin_there("turn", row.next_turn_id)
    });
    origins
}

pub(super) fn text_of(whole: &WholeSession, question: &str) -> Value {
    json!({
        "state": state::state(&whole.exchanges, whole.ledger.as_ref()),
        "questions": questions(),
        THIS_QUESTION: question,
    })
}

fn asked(whole: &WholeSession, question: &str, origins: Vec<Value>) -> Value {
    let text = text_of(whole, question);
    let is_long = text["state"].to_string().chars().count() > MOST_TEXT;
    let kept = if is_long {
        json!({ "digest": digest_of(&text["state"], &text["questions"]) })
    } else {
        text
    };
    made_from(kept, origins)
}

pub fn of_pause(row: &PauseRow, whole: &WholeSession) -> Vec<NewExample> {
    let Some(ledger) = whole.ledger.as_ref().filter(|_| is_whole(whole)) else {
        return Vec::new();
    };
    let seen_at = if row.by_the_operator {
        row.next_at
    } else {
        row.next_closed_at.unwrap_or(row.next_at)
    };
    shown_by(row, asks_in(&whole.exchanges))
        .into_iter()
        .map(|shown| {
            let case = Case {
                variant: QUESTION_SET,
                question_key: shown.question.to_owned(),
                item_key: subject_key(row.session_id, ledger.turns),
                group_key: row.group_key.clone(),
                session_id: row.session_id,
                decided_at: row.decided_at,
                features: numbers_of(ledger, &whole.exchanges),
                ask: Some(asked(whole, shown.question, origins(row, &whole.exchanges))),
            };
            case.shown_by(
                shown.source,
                &shown.target,
                format!("turn:{}", row.next_turn_id),
                seen_at,
            )
        })
        .collect()
}

#[cfg(test)]
#[path = "pauses_tests.rs"]
mod tests;
