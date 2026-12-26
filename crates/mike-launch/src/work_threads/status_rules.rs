use serde_json::{Value, json};

use super::status_suggest::{DONE, PARKED_STATUS};

pub const VERSION: &str = "thread_status_v1";
pub const OBLIGATIONS_LEFT: &str = "the thread still lists work, a blocker or a question";
pub const NOT_SAID_TO_BE_PARKED: &str = "the thread does not say that it is parked";
const NOTHING: [&str; 7] = [
    "none",
    "nothing",
    "no blocker",
    "no open question",
    "no next step",
    "no question",
    "n/a",
];
const PARKED_WORDS: [&str; 5] = ["parked", "paused", "shelved", "postponed", "on hold"];
const DONE_WORDS: [&str; 9] = [
    "done",
    "merged",
    "deployed",
    "closed",
    "finished",
    "complete",
    "completed",
    "shipped",
    "landed",
];
const WAIT_WORDS: [&str; 7] = [
    "waiting", "waits", "awaiting", "blocked", "until", "pending", "parked",
];
const WORK_WORDS: [&str; 10] = [
    "build",
    "write",
    "implement",
    "fix",
    "merge",
    "deploy",
    "review",
    "run",
    "add",
    "test",
];
const LONG_TEXT: f64 = 8.0;

pub fn says_nothing(text: &str) -> bool {
    let text = text.to_lowercase();
    let text = text.trim_start_matches(|letter: char| !letter.is_alphanumeric());
    text.is_empty() || NOTHING.iter().any(|words| text.starts_with(words))
}

fn obligations_left(facts: &Value) -> bool {
    ["next_up", "blockers", "open_questions"]
        .iter()
        .any(|field| !says_nothing(facts[field].as_str().unwrap_or_default()))
}

fn says_it_is_parked(facts: &Value) -> bool {
    ["tldr", "next_up"]
        .iter()
        .filter_map(|field| facts[field].as_str())
        .any(|text| {
            let text = text.to_lowercase();
            PARKED_WORDS.iter().any(|word| text.contains(word))
        })
}

pub fn held_back(status: &str, facts: &Value) -> Option<&'static str> {
    if status == DONE && obligations_left(facts) {
        return Some(OBLIGATIONS_LEFT);
    }
    if status == PARKED_STATUS && !says_it_is_parked(facts) {
        return Some(NOT_SAID_TO_BE_PARKED);
    }
    None
}

fn count(text: &str, words: &[&str], most: usize) -> f64 {
    let lower = text.to_lowercase();
    let said: std::collections::BTreeSet<&str> = lower
        .split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| words.contains(word))
        .collect();
    said.len().min(most) as f64 / most as f64
}

pub fn numbers(facts: &Value) -> Value {
    let text = |field: &str| facts[field].as_str().unwrap_or_default();
    let length = |field: &str| (text(field).chars().count() as f64).ln_1p() / LONG_TEXT;
    let nothing = |field: &str| f64::from(u8::from(says_nothing(text(field))));
    let report = format!("{} {}", text("tldr"), text("where_we_are"));
    json!({
        "no_next_step": nothing("next_up"),
        "no_blocker": nothing("blockers"),
        "no_question": nothing("open_questions"),
        "next_step_length": length("next_up"),
        "blocker_length": length("blockers"),
        "question_length": length("open_questions"),
        "report_length": length("where_we_are"),
        "done_words": count(&report, &DONE_WORDS, 4),
        "done_words_in_tldr": count(text("tldr"), &DONE_WORDS, 3),
        "wait_words": count(&report, &WAIT_WORDS, 4),
        "wait_words_in_next_step": count(text("next_up"), &WAIT_WORDS, 4),
        "work_words_in_next_step": count(text("next_up"), &WORK_WORDS, 5),
    })
}

#[cfg(test)]
#[path = "status_rules_tests.rs"]
mod tests;
