pub mod examples;
pub mod numbers;

#[cfg(test)]
mod examples_db_tests;

use std::collections::BTreeMap;

use serde_json::Value;

use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::this_answer::this_answer;
use crate::reminders::supply_floor::POINT;
use crate::reminders::supply_floor::step::is_about;

pub use examples::sync_lesson_step_examples;

pub const AXIS: &str = "step_*";

pub fn effective_step(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (_, answer) = this_answer(answers, ask)?;
    Some(is_about(answer.noul()?).to_string())
}

pub fn composers() -> Vec<Composer> {
    vec![Composer {
        point: POINT,
        axis: AXIS,
        version: 1,
        effective: effective_step,
    }]
}

#[cfg(test)]
#[path = "effective_tests.rs"]
mod effective_tests;
