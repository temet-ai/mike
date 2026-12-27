use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::FromRow;

use super::examples::{CARRIED_OUT, Case};
use super::said_later::{finds_it_wrong, tells_to_land, tells_to_undo};
use crate::api::eval::prelabel;
use crate::llm::decisions::learning::{NewExample, made_from, origin_read, origin_there};
use crate::store::persistence::eval_runs::turn_texts::PrelabelTurn;

#[derive(Debug, Clone, FromRow)]
pub struct CarriedOutRow {
    pub reply_id: i64,
    pub session_id: i64,
    pub decided_at: DateTime<Utc>,
    pub next_prompt: String,
    pub turn_id: i64,
    pub user_prompt: String,
    pub closing_reply: Option<String>,
    pub landed_by: Option<i64>,
    pub landed_at: Option<DateTime<Utc>>,
    pub undone_by: Option<i64>,
    pub undone_at: Option<DateTime<Utc>>,
    pub reworked_by: Option<i64>,
    pub reworked_at: Option<DateTime<Utc>>,
    pub group_key: String,
}

type Act = (&'static str, i64, DateTime<Utc>);

fn act(row: &CarriedOutRow) -> Option<Act> {
    let said = &row.next_prompt;
    let when = |holds: bool, label, by: Option<i64>, at: Option<DateTime<Utc>>| {
        let (by, at) = by.zip(at).filter(|_| holds)?;
        Some((label, by, at))
    };
    let landed = when(
        tells_to_land(said) && row.undone_by.is_none(),
        "accepted",
        row.landed_by,
        row.landed_at,
    );
    let undone = when(
        tells_to_undo(said),
        "corrected",
        row.undone_by,
        row.undone_at,
    );
    let reworked = when(
        finds_it_wrong(said),
        "corrected",
        row.reworked_by,
        row.reworked_at,
    );
    match (landed, undone.or(reworked)) {
        (Some(_), Some(_)) => None,
        (landed, corrected) => landed.or(corrected),
    }
}

pub fn of_carried_out(row: &CarriedOutRow) -> Option<NewExample> {
    let (label, tool_use, at) = act(row)?;
    let turn = PrelabelTurn {
        turn_id: row.turn_id,
        session_id: row.session_id,
        user_prompt: row.user_prompt.clone(),
        closing_reply: row.closing_reply.clone(),
        next_prompt: row.next_prompt.clone(),
    };
    let group = [&turn];
    let mut origins = vec![
        origin_read("turn", row.turn_id, &row.user_prompt),
        origin_read("turn", row.reply_id, &row.next_prompt),
        origin_there("tool_use", tool_use),
    ];
    if let Some(reply) = &row.closing_reply {
        origins.push(origin_read("turn_answer", row.turn_id, reply));
    }
    let case = Case {
        variant: prelabel::QUESTION_SET,
        question_key: prelabel::question_key(row.turn_id),
        item_key: format!("turn:{}", row.turn_id),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.decided_at,
        features: prelabel::numbers_of(&turn),
        ask: Some(made_from(
            json!({
                "state": prelabel::state(&group),
                "questions": prelabel::questions(&group),
            }),
            origins,
        )),
    };
    Some(case.shown_by(CARRIED_OUT, label, format!("tool_use:{tool_use}"), at))
}

#[cfg(test)]
#[path = "carried_out_tests.rs"]
mod tests;
