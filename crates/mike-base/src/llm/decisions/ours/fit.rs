use serde_json::Value;

use super::prompt::stored_text;
use crate::llm::LlmError;
use crate::llm::decisions::schema_error;

pub const CHARS: [usize; 3] = [11_000, 7_500, 5_000];
const ENOUGH: &[usize] = &[8_000, 5_000];
const ENOUGH_FOR_A_REPORT: &[usize] = &[5_000, 3_500];
const ENOUGH_FOR_A_COMMIT: &[usize] = &[3_000];
const ENOUGH_FOR_A_LESSON: &[usize] = &[2_200];
const ENOUGH_FOR_A_SESSION: &[usize] = &[28_000, 14_000];
const LEAVES_ROOM_FOR_ALL: usize = 16_000;

pub fn chat_chars(point: &str) -> &'static [usize] {
    match point {
        "session_judge" => ENOUGH_FOR_A_SESSION,
        _ => &CHARS,
    }
}

pub fn needs_the_room_of_a_call(state: &Value) -> bool {
    stored_text(state).chars().count() > LEAVES_ROOM_FOR_ALL
}

pub fn sheet_chars(point: &str) -> &'static [usize] {
    match point {
        "session_judge" | "turn_judge" => ENOUGH_FOR_A_SESSION,
        "leaf_judge" => ENOUGH_FOR_A_REPORT,
        "fleet_commit_message" => ENOUGH_FOR_A_COMMIT,
        "lesson_supply" => ENOUGH_FOR_A_LESSON,
        _ => ENOUGH,
    }
}

const SHORTEST: usize = 80;
const CUT: &str = " […] ";

pub fn does_not_fit() -> LlmError {
    schema_error("the facts do not fit the model".to_owned())
}

fn longest(value: &Value) -> usize {
    match value {
        Value::String(text) => text.chars().count(),
        Value::Array(items) => items.iter().map(longest).max().unwrap_or(0),
        Value::Object(map) => map.values().map(longest).max().unwrap_or(0),
        _ => 0,
    }
}

pub fn middle_out(text: &str, most: usize) -> String {
    let all = text.chars().count();
    if all <= most {
        return text.to_owned();
    }
    let keep = most.saturating_sub(CUT.chars().count());
    let head = keep / 2;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(all - (keep - head)).collect();
    format!("{start}{CUT}{end}")
}

fn cut(value: &mut Value, most: usize) {
    match value {
        Value::String(text) => *text = middle_out(text, most),
        Value::Array(items) => items.iter_mut().for_each(|item| cut(item, most)),
        Value::Object(map) => map.values_mut().for_each(|item| cut(item, most)),
        _ => {}
    }
}

pub fn within(value: &Value, chars: usize, written: impl Fn(&Value) -> String) -> String {
    let mut text = written(value);
    let mut value = value.clone();
    let mut most = longest(&value);
    while text.chars().count() > chars && most > SHORTEST {
        most = (most * 4 / 5).max(SHORTEST);
        cut(&mut value, most);
        text = written(&value);
    }
    if text.chars().count() > chars {
        text = middle_out(&text, chars);
    }
    text
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn long_texts_lose_their_middle_and_short_ones_stay_whole() {
        let value = json!({"id": 7, "ask": "do it", "log": "a".repeat(5_000) + "END"});
        let text = within(&value, 1_000, Value::to_string);
        assert!(text.chars().count() <= 1_000);
        assert!(text.contains("do it") && text.contains("END") && text.contains(CUT));
        assert_eq!(within(&value, 10_000, Value::to_string), value.to_string());
    }

    #[test]
    fn many_short_texts_are_cut_as_a_whole_at_the_end() {
        let value = json!(vec!["x".repeat(70); 100]);
        assert_eq!(within(&value, 500, Value::to_string).chars().count(), 500);
    }
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod session_tests;
