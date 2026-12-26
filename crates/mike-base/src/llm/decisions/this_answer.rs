use std::collections::BTreeMap;

use serde_json::Value;

use super::Answer;
use super::learning::reading::THIS_QUESTION;

pub fn this_answer<'a>(
    answers: &'a BTreeMap<String, Answer>,
    ask: &Value,
) -> Option<(&'a str, &'a Answer)> {
    let found = match ask.get(THIS_QUESTION).and_then(Value::as_str) {
        Some(key) => answers.get_key_value(key),
        None if answers.len() == 1 => answers.first_key_value(),
        None => None,
    };
    found.map(|(key, answer)| (key.as_str(), answer))
}

#[cfg(test)]
#[path = "this_answer_tests.rs"]
mod tests;
