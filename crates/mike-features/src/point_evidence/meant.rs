use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::FromRow;

use super::examples::{Case, MEANT};
use super::said_later::{Meant, about_an_earlier_message};
use crate::llm::decisions::learning::{NewExample, made_from, origin_read};
use crate::steerer::prod_point::{self, context::Context, questions};

const LONGEST_NUDGE: usize = 160;

#[derive(Debug, Clone, FromRow)]
pub struct MeantRow {
    pub later_turn_id: i64,
    pub later_at: DateTime<Utc>,
    pub later_message: String,
    pub session_id: i64,
    pub turn_id: i64,
    pub decided_at: DateTime<Utc>,
    pub message: String,
    pub nth: i64,
    pub answered_turn_id: i64,
    pub previous_reply: Option<String>,
    pub has_picture: bool,
    pub interrupted: bool,
    pub checks_failed: i32,
    pub tool_errors: i64,
    pub group_key: String,
}

fn names(row: &MeantRow, meant: &Meant) -> bool {
    let is_near = row.nth == 1 && row.message.chars().count() <= LONGEST_NUDGE;
    meant.is_about(&row.message) && (!meant.is_a_nudge() || is_near)
}

fn is_only_a_nudge<'a>(rows: &[&'a MeantRow]) -> Option<(&'a MeantRow, bool)> {
    let said = about_an_earlier_message(&rows.first()?.later_message);
    let [meant] = said.as_slice() else {
        return None;
    };
    let mut about = rows.iter().filter(|row| names(row, meant));
    let row = about.next()?;
    about.next().is_none().then(|| (*row, meant.is_a_nudge()))
}

fn example(row: &MeantRow, only_nudge: bool) -> Option<NewExample> {
    let reply = row.previous_reply.as_deref();
    let context = Context {
        has_picture: row.has_picture,
        interrupted: row.interrupted,
        checks_failed: row.checks_failed,
        tool_errors: row.tool_errors,
    };
    let tail = prod_point::reply_tail(reply);
    if row.message.trim().is_empty()
        || prod_point::settled_by_the_words(&row.message, tail, &context).is_some()
    {
        return None;
    }
    let state = prod_point::state(&row.message, reply);
    let mut origins = vec![
        origin_read("turn", row.turn_id, &row.message),
        origin_read("turn", row.later_turn_id, &row.later_message),
    ];
    if let Some(reply) = reply {
        origins.push(origin_read("turn_answer", row.answered_turn_id, reply));
    }
    let case = Case {
        variant: prod_point::QUESTION_SET,
        question_key: questions::ONLY_NUDGE.to_owned(),
        item_key: format!("turn:{}", row.answered_turn_id),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.decided_at,
        features: prod_point::features::of(&state, &context),
        ask: Some(made_from(
            json!({ "state": state, "questions": questions::questions() }),
            origins,
        )),
    };
    Some(case.shown_by(
        MEANT,
        &only_nudge.to_string(),
        format!("turn:{}", row.later_turn_id),
        row.later_at,
    ))
}

pub fn of_meant(rows: &[MeantRow]) -> Vec<NewExample> {
    let mut by_message: BTreeMap<i64, Vec<&MeantRow>> = BTreeMap::new();
    for row in rows {
        by_message.entry(row.later_turn_id).or_default().push(row);
    }
    by_message
        .values()
        .filter_map(|rows| {
            let (row, only_nudge) = is_only_a_nudge(rows)?;
            example(row, only_nudge)
        })
        .collect()
}

#[cfg(test)]
#[path = "meant_tests.rs"]
mod tests;
