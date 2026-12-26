use std::collections::BTreeMap;

use serde_json::Value;

use super::compose::{SessionDecision, compose, held_by, level_of, quality_of};
use super::ledger::LeftOpen;
use super::live::keeps_model;
use super::questions::{OUTCOME, QUALITY};
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;

fn stored(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<SessionDecision> {
    let left_open = ask
        .pointer("/state/ledger/left_open/0")
        .and_then(Value::as_str)
        .and_then(LeftOpen::from_code);
    let decision = held_by(compose(&Asked::answered(answers.clone()))?, left_open);
    (!keeps_model(&decision)).then_some(decision)
}

pub fn outcome(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    Some(stored(answers, ask)?.outcome.to_owned())
}

pub fn quality(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let read = if answers.contains_key(OUTCOME) {
        stored(answers, ask)?.quality
    } else {
        answers.get(QUALITY).and_then(quality_of)
    };
    read.map(|quality| level_of(quality).to_string())
}
