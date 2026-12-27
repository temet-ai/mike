use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::json;
use sqlx::types::Json;

use super::super::next_message::{NextSaid, ONLY_APPROVES, ORDERED_AGAIN};
use super::{Shown, composers};
use crate::llm::decisions::learning::{NewExample, origin_read, origin_there};

fn examples(shown: &Shown) -> Vec<NewExample> {
    super::examples(shown, &HashMap::new())
}

fn shown(applied: Option<bool>, acted: Option<bool>, variant: &str) -> Shown {
    Shown {
        item_id: 12,
        session_id: 3,
        group_key: "session:3".to_owned(),
        source_key: "turn:7".to_owned(),
        available_at: DateTime::<Utc>::UNIX_EPOCH,
        applied,
        moment_came: None,
        acted,
        followed: None,
        names: Json(vec!["make".to_owned()]),
        held_out: false,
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

#[test]
fn what_the_operator_said_next_is_his_own_answer_on_its_own_axis() {
    let of = |item_id, corrects, source| {
        let said = NextSaid {
            corrects,
            source,
            source_key: "turn:8".to_owned(),
            available_at: DateTime::<Utc>::UNIX_EPOCH,
        };
        HashMap::from([(item_id, said)])
    };
    let bare = shown(None, None, "supply_verdict_v6");
    for (corrects, source) in [(true, ORDERED_AGAIN), (false, ONLY_APPROVES)] {
        let made = super::examples(&bare, &of(12, corrects, source));
        assert_eq!(made.len(), 1);
        let one = &made[0];
        assert_eq!(one.axis, "next_message_corrects_memory");
        assert_eq!(
            (one.source.as_str(), one.writer.as_str()),
            (source, "operator")
        );
        assert_eq!(one.target, corrects.to_string());
        assert_eq!(one.source_key, "turn:8");
        assert!(one.features.get("next_words").is_some());
    }
    assert!(super::examples(&bare, &of(13, true, ORDERED_AGAIN)).is_empty());
    let program = shown(None, None, "supply_verdict_program_v2");
    assert!(
        super::examples(&program, &of(12, false, ONLY_APPROVES)).is_empty(),
        "a program's next prompt is not his word"
    );
}

#[test]
fn an_order_that_could_go_either_way_trains_and_a_held_out_family_stays_held_out() {
    let said = |followed, acted, held_out, reply: &str| {
        let mut given = shown(None, acted, "supply_verdict_v6");
        (given.followed, given.held_out) = (followed, held_out);
        if let Some(state) = given.state.as_mut() {
            state["final_reply"] = json!(reply);
        }
        let made = examples(&given);
        let one = made.first().cloned();
        one.map(|one| (one.axis, one.source, one.target))
    };
    let of = |source: &str, target: &str| {
        let axis = "acted_on_memory".to_owned();
        Some((axis, source.to_owned(), target.to_owned()))
    };
    let used = (Some(true), Some(true));
    assert_eq!(
        said(used.0, used.1, false, ""),
        of("lesson_followed", "true")
    );
    assert_eq!(said(used.0, used.1, true, ""), of("lesson_action", "true"));
    assert_eq!(
        said(Some(false), None, false, "Pushed."),
        of("lesson_followed", "false")
    );
    assert_eq!(said(Some(false), None, true, "Pushed."), None);
    assert_eq!(
        said(Some(false), None, false, "Pushed. I left out Make check."),
        None,
        "a reply that names it may rely on it"
    );
    assert_eq!(
        said(None, Some(true), false, ""),
        of("lesson_action", "true")
    );
}

#[test]
fn an_order_obeyed_without_its_moment_is_no_proof_that_the_situation_was_met() {
    let said = |moment_came| {
        let mut linted = shown(Some(true), Some(true), "supply_verdict_v6");
        linted.moment_came = moment_came;
        let made = examples(&linted);
        let of_situation = made.iter().filter(|one| one.axis == "situation_met");
        of_situation
            .map(|one| (one.source.clone(), one.target.clone()))
            .collect::<Vec<_>>()
    };
    let only = |source: &str, target: &str| vec![(source.to_owned(), target.to_owned())];
    assert_eq!(
        said(Some(false)),
        only("lesson_moment_came", "false"),
        "linted, never deployed"
    );
    assert_eq!(said(Some(true)), only("lesson_moment_came", "true"));
    assert_eq!(
        said(None),
        only("lesson_applied", "true"),
        "a hint, kept apart"
    );
}
