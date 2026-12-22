use std::collections::BTreeMap;

use super::compose;
use super::state::{NoteInput, state, tail_chars};
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;

fn asked(about: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        "about_this_work".to_owned(),
        Answer::Noul {
            noul: about,
            confidence: None,
        },
    )]))
}

#[test]
fn compose_note_about_other_work_is_held() {
    assert_eq!(compose(&asked(0.2)).map(|g| g.send), Some(false));
}

#[test]
fn compose_note_about_this_work_is_sent() {
    assert_eq!(compose(&asked(0.9)).map(|g| g.send), Some(true));
}

#[test]
fn compose_failed_ask_is_none() {
    assert!(compose(&Asked::failed_with("timeout")).is_none());
}

#[test]
fn state_numbers_the_last_calls_and_keeps_the_turn_end() {
    let lines: Vec<String> = (0..45).map(|i| format!("Bash: step {i}")).collect();
    let ending = format!("{}the end", "x".repeat(2000));
    let input = NoteInput {
        note: "You asked for the export.",
        operator_ask: "export it",
        tool_lines: &lines,
        final_text: &ending,
    };
    let s = state(&input);
    let calls = s["tool_calls"].as_array().cloned().unwrap_or_default();
    assert_eq!(calls.len(), 40);
    assert_eq!(calls[0], "T00| Bash: step 5");
    assert!(
        s["final_text"]
            .as_str()
            .is_some_and(|t| t.ends_with("the end"))
    );
    assert_eq!(
        s["final_text"].as_str().map(|t| t.chars().count()),
        Some(1500)
    );
}

#[test]
fn tail_chars_keeps_short_text_whole() {
    assert_eq!(tail_chars("done", 10), "done");
}
