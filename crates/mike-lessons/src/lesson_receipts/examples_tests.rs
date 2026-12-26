use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::types::Json;

use super::{Shown, composers, examples};
use crate::llm::decisions::learning::{origin_read, origin_there};

fn shown(applied: Option<bool>, acted: Option<bool>, variant: &str) -> Shown {
    Shown {
        item_id: 12,
        session_id: 3,
        group_key: "session:3".to_owned(),
        source_key: "turn:7".to_owned(),
        available_at: DateTime::<Utc>::UNIX_EPOCH,
        applied,
        acted,
        program: variant.contains("program"),
        origins: Json(vec![
            origin_read("lesson", 5, "Before deploying, read the log."),
            origin_there("request", 40),
        ]),
        decided_at: DateTime::<Utc>::UNIX_EPOCH,
        variant: variant.to_owned(),
        state: Some(json!({
            "memory": {"text": "Before deploying, read the log."},
            "supplied_turn_tool_calls": ["Bash scripts/deploy"],
            "turn_reaction_recorded_by_the_turn_judge": "corrected",
        })),
        numbers: None,
        answers: Some(json!({
            "situation_met": {"type": "noul", "noul": 0.9},
            "acted_on_memory": {"type": "noul", "noul": 0.5},
        })),
        answered_variant: Some(variant.to_owned()),
    }
}

#[test]
fn examples_of_an_earlier_question_set_ask_again_without_the_judges_reaction() {
    let made = examples(&shown(Some(false), None, "supply_verdict_v5"));
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].variant, "supply_verdict_v6");
    assert_eq!(
        (made[0].axis.as_str(), made[0].target.as_str()),
        ("situation_met", "false")
    );
    assert_eq!(made[0].incumbent, None);
    let ask = made[0].ask.clone().unwrap_or_default();
    assert!(ask["questions"].get("situation_met").is_some());
    assert_eq!(ask["question_key"], "situation_met");
    assert_eq!(ask["origins"][0]["kind"], "lesson");
    assert_eq!(ask["origins"][1]["digest"], "here");
    assert!(!ask.to_string().contains("reaction"));
}

#[test]
fn examples_of_the_current_question_set_keep_what_mike_acted_on() {
    let made = examples(&shown(Some(true), Some(true), "supply_verdict_program_v2"));
    let axes: Vec<_> = made
        .iter()
        .map(|one| {
            (
                one.axis.as_str(),
                one.source.as_str(),
                one.incumbent.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        axes,
        [
            ("situation_met", "lesson_applied", Some("true")),
            ("acted_on_memory", "lesson_action", None),
        ],
        "an answer in the middle band is one mike did not act on"
    );
    assert_eq!(made[0].variant, "supply_verdict_program_v2");
    let asks = made.iter().filter_map(|one| one.ask.as_ref());
    let about: Vec<_> = asks.map(|ask| ask["question_key"].clone()).collect();
    assert_eq!(about, ["situation_met", "acted_on_memory"]);
}

#[test]
fn examples_of_a_program_turn_asked_as_a_person_turn_teach_neither_audience() {
    let mut mixed = shown(Some(false), None, "supply_verdict_v5");
    mixed.program = true;
    assert!(examples(&mixed).is_empty(), "its prompt was left out");
    let mut refiled = shown(Some(false), None, "supply_verdict_program_v2");
    refiled.program = false;
    assert!(examples(&refiled).is_empty());
    let own = examples(&shown(Some(false), None, "supply_verdict_program_v1"));
    assert_eq!(own[0].variant, "supply_verdict_program_v2");
}

#[test]
fn examples_without_the_facts_are_left_out_and_kept_numbers_win() {
    let mut bare = shown(Some(true), None, "supply_verdict_v6");
    bare.numbers = Some(json!({"situation_met": {"calls": 1.0}}));
    let made = examples(&bare);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].features, json!({"calls": 1.0}));
    for emptied in [None, Some(json!({}))] {
        bare.state = emptied;
        assert!(examples(&bare).is_empty(), "its text was withdrawn");
    }
    assert!(examples(&shown(None, None, "supply_verdict_v6")).is_empty());
}

#[test]
fn composers_answer_as_the_verdict_acts_and_stay_silent_between() {
    let answers = |situation: f64, acted: f64| {
        serde_json::from_value(json!({
            "situation_met": {"type": "noul", "noul": situation},
            "acted_on_memory": {"type": "noul", "noul": acted},
        }))
        .unwrap_or_default()
    };
    let says = |axis: &str, situation: f64, acted: f64| {
        composers()
            .iter()
            .find(|composer| composer.axis == axis)
            .and_then(|composer| (composer.effective)(&answers(situation, acted), &json!({})))
    };
    assert_eq!(says("situation_met", 0.4, 0.9).as_deref(), Some("false"));
    assert_eq!(says("acted_on_memory", 0.9, 0.9).as_deref(), Some("true"));
    assert_eq!(says("acted_on_memory", 0.9, 0.5), None);
    assert_eq!(says("next_message_corrects_memory", 0.9, 0.9), None);
}
