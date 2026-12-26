use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{Compared, author, correction, decides, evidence, is_claude, jev_was_right, schema};
use crate::decision_labels::LabelSettings;
use crate::llm::decisions::Answer;
use crate::parts::PartSettings as _;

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
    assert_eq!(
        jev_was_right(Compared::Every, &jev, &Value::Null, &both),
        Some(true)
    );
    let one = json!({"a": true, "b": true});
    assert_eq!(
        jev_was_right(Compared::Every, &jev, &Value::Null, &one),
        Some(false)
    );
    assert_eq!(
        jev_was_right(Compared::Every, &jev, &Value::Null, &json!({"a": true})),
        None
    );
}

#[test]
fn a_decisive_question_is_the_only_one_that_counts() {
    let jev = answers(vec![("who", choice("s1")), ("writes", noul(0.9))]);
    let second = json!({"who": "s1", "writes": false});
    assert_eq!(
        jev_was_right(Compared::One("who"), &jev, &Value::Null, &second),
        Some(true)
    );
    assert_eq!(
        jev_was_right(Compared::Every, &jev, &Value::Null, &second),
        Some(false)
    );
}

#[test]
fn a_refused_or_missing_answer_gives_no_label() {
    let refused = answers(vec![("a", Answer::Refusal)]);
    assert_eq!(
        jev_was_right(Compared::Every, &refused, &Value::Null, &json!({"a": true})),
        None
    );
    assert_eq!(
        jev_was_right(Compared::Every, &BTreeMap::new(), &Value::Null, &json!({})),
        None
    );
}

#[test]
fn only_a_claude_model_writes_these_labels() {
    assert!(is_claude("claude/sonnet"));
    assert!(!is_claude("typesafe/jev-1.14"));
    assert!(!is_claude("google/gemini-3.5-flash-lite"));
}

#[test]
fn the_turn_judge_is_compared_on_what_its_answers_add_up_to() {
    let jev = answers(vec![
        ("reaction", choice("accepted")),
        ("delivery", choice("delivered")),
        ("backed_by_a_check", noul(0.1)),
    ]);
    let says = |reaction: &str, checked: bool| {
        json!({
            "reaction": reaction,
            "delivery": "delivered",
            "backed_by_a_check": checked,
        })
    };
    let right = |second| jev_was_right(Compared::ReactionAndDelivery, &jev, &Value::Null, &second);
    assert_eq!(
        right(says("accepted", true)),
        Some(true),
        "the check is no axis"
    );
    assert_eq!(right(says("redirected", false)), Some(false));
    assert_eq!(right(json!({"reaction": "accepted"})), None);
}

#[test]
fn the_turn_judges_second_answer_keeps_the_reaction_and_the_delivery_it_adds_up_to() {
    let jev = answers(vec![
        ("reaction", choice("accepted")),
        ("delivery", choice("partial")),
    ]);
    let second = json!({"reaction": "accepted", "delivery": "delivered"});
    assert_eq!(
        evidence(
            Compared::ReactionAndDelivery,
            &jev,
            second.clone(),
            "claude/sonnet"
        ),
        json!({
            "answers": second.clone(),
            "model": "claude/sonnet",
            "reaction": "accepted",
            "delivery": "delivered",
        })
    );
    assert_eq!(
        evidence(Compared::Every, &jev, second.clone(), "claude/sonnet"),
        json!({"answers": second, "model": "claude/sonnet"})
    );
}

fn pick(session: &str, probability: f64, writes: f64) -> BTreeMap<String, Answer> {
    let who = Answer::Choice {
        choice: session.to_owned(),
        probabilities: BTreeMap::from([(session.to_owned(), probability)]),
        confidence: None,
    };
    answers(vec![("who", who), ("writes", noul(writes))])
}

#[test]
fn an_author_is_compared_as_mike_decided_it() {
    let at = json!({"writes_at": 0.7, "pick_at": 0.6});
    let right = |jev: &BTreeMap<String, Answer>, second: Value| {
        jev_was_right(Compared::Decided(author), jev, &at, &second)
    };
    let nobody = json!({"who": "unknown", "writes": false});
    let s1 = json!({"who": "s1", "writes": true});
    let named = pick("s1", 0.9, 0.9);
    assert_eq!(right(&named, s1.clone()), Some(true));
    assert_eq!(right(&named, nobody.clone()), Some(false));
    for held in [pick("s1", 0.9, 0.2), pick("s1", 0.5, 0.9)] {
        assert_eq!(right(&held, nobody.clone()), Some(true));
        assert_eq!(right(&held, s1.clone()), Some(false));
    }
}

#[test]
fn a_message_mike_left_undecided_is_not_asked_again() {
    let at = json!({"correction_at": 0.7, "clarification_at": 0.3});
    let compared = Compared::Decided(correction);
    let jev = |p: f64| answers(vec![("corrects_prior_turn", noul(p))]);
    let yes = json!({"corrects_prior_turn": true});
    assert_eq!(jev_was_right(compared, &jev(0.8), &at, &yes), Some(true));
    assert_eq!(jev_was_right(compared, &jev(0.1), &at, &yes), Some(false));
    assert_eq!(jev_was_right(compared, &jev(0.6), &at, &yes), None);
    assert!(decides(compared, &jev(0.8), &at));
    assert!(!decides(compared, &jev(0.6), &at));
}

#[test]
fn second_answers_a_day_are_limited_to_what_an_hourly_worker_asks() {
    let declared = LabelSettings::declared();
    let limit = declared
        .iter()
        .find(|setting| setting.key == "decision_labels.second_judge_per_day")
        .and_then(|setting| setting.max_i64);
    assert_eq!(limit, Some(24));
}
