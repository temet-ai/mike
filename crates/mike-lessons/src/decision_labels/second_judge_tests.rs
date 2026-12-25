use std::collections::BTreeMap;

use serde_json::json;

use super::{is_claude, jev_was_right, schema};
use crate::llm::decisions::Answer;

fn noul(noul: f64) -> Answer {
    Answer::Noul {
        noul,
        confidence: None,
    }
}

fn choice(choice: &str) -> Answer {
    Answer::Choice {
        choice: choice.to_owned(),
        probabilities: BTreeMap::new(),
        confidence: None,
    }
}

fn answers(pairs: Vec<(&str, Answer)>) -> BTreeMap<String, Answer> {
    pairs.into_iter().map(|(k, a)| (k.to_owned(), a)).collect()
}

#[test]
fn schema_asks_a_boolean_or_one_of_the_options() {
    let found = schema(&json!({
        "who": {"type": "choice", "instructions": "", "criteria": {"s1": "a", "unknown": "b"}},
        "writes": {"type": "noul", "instructions": "", "criteria": {"true": "", "false": ""}},
    }));
    assert_eq!(
        found,
        Some(json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["who", "writes"],
            "properties": {
                "who": {"type": "string", "enum": ["s1", "unknown"]},
                "writes": {"type": "boolean"},
            },
        }))
    );
    assert_eq!(schema(&json!({})), None);
    assert_eq!(schema(&json!({"q": {"type": "score"}})), None);
}

#[test]
fn jev_is_right_when_every_answer_matches() {
    let jev = answers(vec![("a", noul(0.8)), ("b", noul(0.2))]);
    let both = json!({"a": true, "b": false});
    assert_eq!(jev_was_right(None, &jev, &both), Some(true));
    let one = json!({"a": true, "b": true});
    assert_eq!(jev_was_right(None, &jev, &one), Some(false));
    assert_eq!(jev_was_right(None, &jev, &json!({"a": true})), None);
}

#[test]
fn a_decisive_question_is_the_only_one_that_counts() {
    let jev = answers(vec![("who", choice("s1")), ("writes", noul(0.9))]);
    let second = json!({"who": "s1", "writes": false});
    assert_eq!(jev_was_right(Some("who"), &jev, &second), Some(true));
    assert_eq!(jev_was_right(None, &jev, &second), Some(false));
}

#[test]
fn a_refused_or_missing_answer_gives_no_label() {
    let refused = answers(vec![("a", Answer::Refusal)]);
    assert_eq!(jev_was_right(None, &refused, &json!({"a": true})), None);
    assert_eq!(jev_was_right(None, &BTreeMap::new(), &json!({})), None);
}

#[test]
fn only_a_claude_model_writes_these_labels() {
    assert!(is_claude("claude/sonnet"));
    assert!(!is_claude("typesafe/jev-1.14"));
    assert!(!is_claude("google/gemini-3.5-flash-lite"));
}
