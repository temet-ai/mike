use std::collections::BTreeMap;

use serde_json::Value;

use super::compose::{SessionDecision, compose, held_by, level_of};
use super::ledger::LeftOpen;
use super::live::keeps_model;
use super::questions::questions;
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;

fn whole_call(answers: &BTreeMap<String, Answer>) -> Asked {
    Asked {
        expected: questions().len(),
        ..Asked::answered(answers.clone())
    }
}

fn held_as_live(decision: SessionDecision, ask: &Value) -> Option<SessionDecision> {
    let ledger = ask.pointer("/state/ledger")?;
    if ledger.is_null() {
        return Some(decision);
    }
    match ledger.get("left_open")?.as_array()?.first() {
        Some(first) => {
            let known = LeftOpen::from_code(first.as_str()?)?;
            Some(held_by(decision, Some(known)))
        }
        None => Some(decision),
    }
}

fn stored(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<SessionDecision> {
    let decision = held_as_live(compose(&whole_call(answers))?, ask)?;
    (!keeps_model(&decision)).then_some(decision)
}

pub fn outcome(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    Some(stored(answers, ask)?.outcome.to_owned())
}

pub fn quality(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let quality = stored(answers, ask)?.quality?;
    Some(level_of(quality).to_string())
}
