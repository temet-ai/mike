use serde_json::Value;

use super::prompt::stored_text;
use crate::llm::LlmError;
use crate::llm::decisions::schema_error;

pub const CHARS: [usize; 3] = [11_000, 7_500, 5_000];
const ENOUGH: &[usize] = &[8_000, 5_000];
const ENOUGH_FOR_A_REPORT: &[usize] = &[5_000, 3_500];
const ENOUGH_FOR_A_COMMIT: &[usize] = &[3_000];
const ENOUGH_FOR_A_LESSON: &[usize] = &[2_200];
const WHOLE: &[usize] = &[28_000];
const LEAVES_ROOM_FOR_ALL: usize = 16_000;

pub fn chat_chars(point: &str) -> &'static [usize] {
    match point {
        "session_judge" => WHOLE,
        _ => &CHARS,
    }
}

pub fn needs_the_room_of_a_call(state: &Value) -> bool {
    stored_text(state).chars().count() > LEAVES_ROOM_FOR_ALL
}

pub fn sheet_chars(point: &str) -> &'static [usize] {
    match point {
        "session_judge" | "turn_judge" | "correction_classifier" => WHOLE,
        "leaf_judge" => ENOUGH_FOR_A_REPORT,
        "fleet_commit_message" => ENOUGH_FOR_A_COMMIT,
        "lesson_supply" => ENOUGH_FOR_A_LESSON,
        _ => ENOUGH,
    }
}

pub fn is_long_and_read_whole(point: &str, state: &Value) -> bool {
    is_read_whole(point) && needs_the_room_of_a_call(state)
}

const WHOLE_OR_NOT_AT_ALL: &[&str] = &["session_judge", "turn_judge", "correction_classifier"];
const REFUSED_FOR_ITS_LENGTH: (&str, &str) = ("the facts have ", "; nothing was sent");
const MORE_THAN_THE_SERVER_READS: &str = "exceeds the available context size";
const SHORTEST: usize = 80;
const CUT: &str = " […] ";

fn is_read_whole(point: &str) -> bool {
    WHOLE_OR_NOT_AT_ALL.contains(&point)
}

pub fn tries<'a>(point: &str, limits: &'a [usize]) -> &'a [usize] {
    if is_read_whole(point) {
        &limits[..limits.len().min(1)]
    } else {
        limits
    }
}

pub fn does_not_fit() -> LlmError {
    schema_error("the facts do not fit the model".to_owned())
}

pub fn refuse_to_cut(point: &str, state: &Value, chars: usize) -> Result<(), LlmError> {
    let long = stored_text(state).chars().count();
    if is_read_whole(point) && long > chars {
        let (start, end) = REFUSED_FOR_ITS_LENGTH;
        return Err(schema_error(format!(
            "{start}{long} characters, and the local model reads at most {chars} of them at {point}{end}"
        )));
    }
    Ok(())
}

pub fn can_never_fit(error: &LlmError) -> bool {
    let LlmError::Schema(why) = error else {
        return false;
    };
    let why = why.to_string();
    let (start, end) = REFUSED_FOR_ITS_LENGTH;
    (why.starts_with(start) && why.ends_with(end)) || why.contains(MORE_THAN_THE_SERVER_READS)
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
