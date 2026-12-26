use std::collections::BTreeMap;

use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::llm::decisions::record::DecisionSubject;

const OPPORTUNITIES: Uuid = Uuid::from_u128(0x7d1b_50f0_9a5e_4c2b_8d39_71e8_0a26_1231);

struct Named {
    point: &'static str,
    prefix: &'static str,
    kind: &'static str,
    within_subject: bool,
}

const fn named(
    point: &'static str,
    prefix: &'static str,
    kind: &'static str,
    within_subject: bool,
) -> Named {
    Named {
        point,
        prefix,
        kind,
        within_subject,
    }
}

static NAMED: [Named; 11] = [
    named("lesson_supply", "lesson_", "lesson", true),
    named("lesson_supply", "situation_", "lesson", true),
    named("lesson_audience", "audience_", "lesson", false),
    named("lesson_relate", "relation_", "lesson", true),
    named("lesson_shape", "lesson_", "lesson", false),
    named("topic_assign", "lesson_", "lesson", false),
    named("proposal_order", "proposal_", "lesson", false),
    named("semantic_tag", "correction_", "semantic_item", false),
    named("probe_session", "session_", "session", false),
    named("label_prelabel", "turn_", "turn", false),
    named("fleet_effort", "step_", "request", false),
];

pub fn axis(question_key: &str) -> String {
    let mut axis = String::with_capacity(question_key.len());
    let mut in_number = false;
    for c in question_key.chars() {
        if c.is_ascii_digit() {
            if !in_number {
                axis.push('*');
            }
            in_number = true;
        } else {
            axis.push(c);
            in_number = false;
        }
    }
    axis
}

fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let ordered: BTreeMap<&String, Value> = map
                .iter()
                .map(|(key, value)| (key, sorted(value)))
                .collect();
            Value::Object(
                ordered
                    .into_iter()
                    .map(|(key, value)| (key.clone(), value))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

pub fn hash_of(value: &Value) -> String {
    let digest = Sha256::digest(sorted(value).to_string().as_bytes());
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

pub fn subject_key(subject: &DecisionSubject, facts_hash: &str) -> String {
    if let Some(named) = &subject.trace.subject_key {
        return named.clone();
    }
    one_event(subject).unwrap_or_else(|| match wider(subject) {
        Some(wider) => format!("{wider}/facts:{facts_hash}"),
        None => format!("facts:{facts_hash}"),
    })
}

fn known(kind: &str, id: Option<i64>) -> Option<String> {
    id.filter(|id| *id > 0).map(|id| format!("{kind}:{id}"))
}

fn one_event(subject: &DecisionSubject) -> Option<String> {
    let uuid = |kind: &str, id: Option<Uuid>| id.map(|id| format!("{kind}:{id}"));
    uuid("message", subject.message_uuid)
        .or_else(|| known("turn", subject.operator_turn_id))
        .or_else(|| known("request", subject.request_id))
        .or_else(|| uuid("intervention", subject.intervention_uuid))
        .or_else(|| uuid("evaluation", subject.evaluation_uuid))
        .or_else(|| known("receipt", subject.check_receipt_id))
        .or_else(|| {
            let sha = subject.commit_sha.as_ref()?;
            Some(format!("commit:{sha}"))
        })
}

fn wider(subject: &DecisionSubject) -> Option<String> {
    known("run", subject.fleet_run_id)
        .map(|run| match &subject.seat {
            Some(seat) => format!("{run}/{seat}"),
            None => run,
        })
        .or_else(|| known("session", subject.session_id))
        .or_else(|| known("project", subject.project_id))
}

pub fn message_key(
    request: Option<i64>,
    answers_turn: Option<i64>,
    stage: Option<&str>,
) -> Option<String> {
    let mut key = known("request", request)?;
    if let Some(turn) = known("turn", answers_turn) {
        key = format!("{key}/{turn}");
    }
    if let Some(stage) = stage {
        key = format!("{key}/stage:{}", hash_of(&Value::from(stage)));
    }
    Some(key)
}

pub fn is_the_same_decision(own: &str, earlier: &str) -> bool {
    own == earlier || earlier.split('/').any(|part| part == own)
}

pub fn group_key(subject: &DecisionSubject, subject_key: &str) -> String {
    if let Some(named) = &subject.trace.group_key {
        return named.clone();
    }
    known("session", subject.session_id)
        .or_else(|| known("run", subject.fleet_run_id))
        .unwrap_or_else(|| subject_key.to_owned())
}

pub fn item_key(point: &str, subject_key: &str, question_key: &str) -> String {
    let named = NAMED.iter().find_map(|named| {
        let id = question_key.strip_prefix(named.prefix)?;
        let is_id = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
        (named.point == point && is_id).then_some((named, id))
    });
    match named {
        Some((named, id)) if named.within_subject => format!("{subject_key}/{}:{id}", named.kind),
        Some((named, id)) => format!("{}:{id}", named.kind),
        None if axis(question_key).contains('*') => format!("{subject_key}/{question_key}"),
        None => subject_key.to_owned(),
    }
}

pub fn opportunity_id(point: &str, variant: &str, subject_key: &str, facts_hash: &str) -> Uuid {
    let mut name = Vec::new();
    for part in [point, variant, subject_key, facts_hash] {
        name.extend_from_slice(&(part.len() as u64).to_le_bytes());
        name.extend_from_slice(part.as_bytes());
    }
    Uuid::new_v5(&OPPORTUNITIES, &name)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
