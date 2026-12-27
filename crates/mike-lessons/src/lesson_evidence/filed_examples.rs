use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::types::Json;

use super::filings::{AGENT, Filed, MEMORY, is_one_statement};
use super::reviews::{
    AGENT_DESCRIPTION, FILED_AS_GUIDANCE, LESSON_AXIS, LOGGED_AS_PROGRESS, SESSION, VERSION,
};
use super::sync::rows;
use crate::lesson_proposer::placement_pick::{HOME_KEY, PERSONA_KEY};
use crate::lesson_proposer::relate_items::placement_items;
use crate::lesson_proposer::relate_pick;
use crate::lesson_proposer::shape_gate::{self, is_worded_like_a_status};
use crate::lesson_shape::{DEFAULT_MAX_CHARS, assess};
use crate::llm::decisions::learning::{NewExample, made_from, origin_there};
use crate::store::persistence::lessons::shape::UncheckedLesson;
use crate::store::persistence::{PersistError, PersistHandle};

const NOT_KNOWN_HERE: &str = "documents_shown";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ProgressLine {
    pub id: i64,
    pub text: String,
    pub session_id: i64,
    pub at: DateTime<Utc>,
    pub group_key: String,
    pub origins: Json<Vec<Value>>,
}

fn of_placement(
    filed: &Filed,
    question: &'static str,
    target: String,
    source: &'static str,
) -> Option<NewExample> {
    let item_key = format!("tool_use:{}", filed.edit);
    let mut item = placement_items(&item_key, None, &filed.text, &[])
        .into_iter()
        .find(|item| item.question_key == question)?;
    item.features.remove(NOT_KNOWN_HERE);
    let mut questions = relate_pick::questions(&[], &[]);
    questions.retain(|key, _| key == question);
    Some(NewExample {
        point: relate_pick::POINT.to_owned(),
        variant: relate_pick::RELATE_SET.to_owned(),
        axis: question.to_owned(),
        item_key: item_key.clone(),
        group_key: filed.group_key.clone(),
        session_id: Some(filed.session_id),
        decided_at: filed.at,
        available_at: filed.at,
        features: Value::Object(item.features),
        target,
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": relate_pick::state(&filed.text, &[], &[]),
                "questions": questions,
            }),
            [origin_there("tool_use", filed.edit)],
        )),
        writer: SESSION.to_owned(),
        source: source.to_owned(),
        source_version: VERSION,
        source_key: item_key,
    })
}

pub fn of_home(filed: &Filed) -> Option<NewExample> {
    of_placement(filed, HOME_KEY, filed.home.to_owned(), FILED_AS_GUIDANCE)
}

pub fn of_no_persona(filed: &Filed) -> Option<NewExample> {
    let may_describe_somebody = [AGENT, MEMORY].contains(&filed.home);
    (!may_describe_somebody)
        .then(|| of_placement(filed, PERSONA_KEY, false.to_string(), FILED_AS_GUIDANCE))
        .flatten()
}

pub fn of_persona(described: &Filed) -> Option<NewExample> {
    of_placement(described, PERSONA_KEY, true.to_string(), AGENT_DESCRIPTION)
}

struct Worded<'a> {
    id: i64,
    text: &'a str,
    states_a_rule: bool,
    source: &'static str,
    item_key: String,
    session_id: i64,
    group_key: &'a str,
    at: DateTime<Utc>,
    origins: Vec<Value>,
}

fn of_wording(worded: Worded<'_>) -> Option<NewExample> {
    let shape = assess(worded.text, None, DEFAULT_MAX_CHARS).shape;
    if !is_worded_like_a_status(None, shape) {
        return None;
    }
    let lesson = UncheckedLesson {
        id: worded.id,
        revision: 1,
        text: worded.text.to_owned(),
        topic: None,
    };
    let group = [&lesson];
    let item = shape_gate::items(&group).into_iter().next()?;
    Some(NewExample {
        point: shape_gate::POINT.to_owned(),
        variant: shape_gate::QUESTION_SET.to_owned(),
        axis: LESSON_AXIS.to_owned(),
        item_key: worded.item_key.clone(),
        group_key: worded.group_key.to_owned(),
        session_id: Some(worded.session_id),
        decided_at: worded.at,
        available_at: worded.at,
        features: Value::Object(item.features),
        target: worded.states_a_rule.to_string(),
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": shape_gate::state(&group),
                "questions": shape_gate::questions(&group),
            }),
            worded.origins,
        )),
        writer: SESSION.to_owned(),
        source: worded.source.to_owned(),
        source_version: VERSION,
        source_key: worded.item_key,
    })
}

pub fn of_guidance(filed: &Filed) -> Option<NewExample> {
    if filed.home == MEMORY {
        return None;
    }
    of_wording(Worded {
        id: filed.edit,
        text: &filed.text,
        states_a_rule: true,
        source: FILED_AS_GUIDANCE,
        item_key: format!("tool_use:{}", filed.edit),
        session_id: filed.session_id,
        group_key: &filed.group_key,
        at: filed.at,
        origins: vec![origin_there("tool_use", filed.edit)],
    })
}

pub fn of_progress(line: &ProgressLine) -> Option<NewExample> {
    let text = line.text.trim();
    if !is_one_statement(text) {
        return None;
    }
    of_wording(Worded {
        id: line.id,
        text,
        states_a_rule: false,
        source: LOGGED_AS_PROGRESS,
        item_key: format!("thread_log:{}", line.id),
        session_id: line.session_id,
        group_key: &line.group_key,
        at: line.at,
        origins: line.origins.0.clone(),
    })
}

pub async fn progress(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let lines: Vec<ProgressLine> =
        rows(persist, include_str!("sql/progress_lines.sql"), since).await?;
    Ok(lines.iter().filter_map(of_progress).collect())
}

#[cfg(test)]
#[path = "filed_examples_tests.rs"]
mod tests;
