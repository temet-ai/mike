pub mod examples;
pub mod numbers;

#[cfg(test)]
mod examples_db_tests;

use std::collections::BTreeMap;

use serde_json::Value;

use crate::lesson_situation::COMES_UP_AT;
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::replay::{Composer, Effective};
use crate::llm::decisions::this_answer::this_answer;
use crate::reminders::supply_floor::step::is_about;
use crate::reminders::supply_floor::{FLOOR, POINT};

pub use examples::sync_lesson_step_examples;

pub const AXIS: &str = "step_*";
pub const SITUATION_AXIS: &str = "situation_*";
pub const ABOUT_AXIS: &str = "lesson_*";

pub fn effective_step(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (_, answer) = this_answer(answers, ask)?;
    Some(is_about(answer.noul()?).to_string())
}

pub fn effective_situation(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (_, answer) = this_answer(answers, ask)?;
    Some((answer.noul()? >= COMES_UP_AT).to_string())
}

pub fn effective_about(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (_, answer) = this_answer(answers, ask)?;
    Some((answer.noul()? >= FLOOR).to_string())
}

pub fn composers() -> Vec<Composer> {
    let of = |axis: &'static str, effective: Effective| Composer {
        point: POINT,
        axis,
        version: 1,
        effective,
    };
    vec![
        of(AXIS, effective_step),
        of(SITUATION_AXIS, effective_situation),
        of(ABOUT_AXIS, effective_about),
    ]
}

#[cfg(test)]
#[path = "effective_tests.rs"]
mod effective_tests;
