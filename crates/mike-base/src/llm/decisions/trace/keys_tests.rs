use serde_json::json;

use super::*;
use crate::llm::decisions::trace::Trace;

#[test]
fn axis_of_indexed_keys_replaces_every_run_of_digits() {
    for (key, wanted) in [
        ("lesson_1462", "lesson_*"),
        ("clause_C2_0", "clause_C*_*"),
        ("who", "who"),
        ("who_3", "who_*"),
        ("backed_by_a_check", "backed_by_a_check"),
    ] {
        assert_eq!(axis(key), wanted);
    }
}

#[test]
fn facts_hash_ignores_the_order_of_keys_and_sees_every_value() {
    let one: Value =
        serde_json::from_str(r#"{"a": 1, "b": {"c": [1, 2], "d": null}}"#).unwrap_or_default();
    let turned: Value =
        serde_json::from_str(r#"{"b": {"d": null, "c": [1, 2]}, "a": 1}"#).unwrap_or_default();
    assert_eq!(hash_of(&one), hash_of(&turned));
    assert_ne!(
        hash_of(&one),
        hash_of(&json!({"a": 1, "b": {"c": [2, 1], "d": null}}))
    );
}

#[test]
fn subject_key_takes_the_narrowest_id_and_falls_back_to_the_facts() {
    let turn = DecisionSubject {
        session_id: Some(4),
        operator_turn_id: Some(55),
        ..DecisionSubject::default()
    };
    assert_eq!(subject_key(&turn, "f"), "turn:55");
    assert_eq!(group_key(&turn, "turn:55"), "session:4");
    let seat = DecisionSubject {
        fleet_run_id: Some(9),
        seat: Some("db".to_owned()),
        ..DecisionSubject::default()
    };
    assert_eq!(subject_key(&seat, "f"), "run:9/db/facts:f");
    assert_eq!(group_key(&seat, "run:9/db/facts:f"), "run:9");
    let nothing = DecisionSubject::default();
    assert_eq!(subject_key(&nothing, "abc"), "facts:abc");
    assert_eq!(group_key(&nothing, "facts:abc"), "facts:abc");
    let own = DecisionSubject {
        trace: Trace {
            subject_key: Some("thread:7/rev:2".to_owned()),
            group_key: Some("thread:7".to_owned()),
            ..Trace::default()
        },
        ..turn
    };
    assert_eq!(subject_key(&own, "f"), "thread:7/rev:2");
    assert_eq!(group_key(&own, "x"), "thread:7");
}

#[test]
fn subject_key_of_an_unknown_request_keeps_two_prompts_of_a_session_apart() {
    let prompt = DecisionSubject {
        session_id: Some(4),
        request_id: Some(0),
        ..DecisionSubject::default()
    };
    assert_eq!(subject_key(&prompt, "one"), "session:4/facts:one");
    assert_eq!(subject_key(&prompt, "two"), "session:4/facts:two");
}

#[test]
fn item_key_names_the_thing_a_question_is_about() {
    for (point, question, wanted) in [
        ("turn_judge", "delivery", "turn:55"),
        ("lesson_supply", "lesson_12", "turn:55/lesson:12"),
        ("lesson_supply", "situation_12", "turn:55/lesson:12"),
        ("lesson_audience", "audience_12", "lesson:12"),
        ("probe_session", "session_8", "session:8"),
        ("repeats_group", "pair_3", "turn:55/pair_3"),
        ("leaf_judge", "clause_C2_0", "turn:55/clause_C2_0"),
    ] {
        assert_eq!(item_key(point, "turn:55", question), wanted, "{point}");
    }
}

#[test]
fn opportunity_id_changes_with_each_part_and_with_nothing_else() {
    let id = opportunity_id("p", "p_v1", "turn:1", "f");
    assert_eq!(id, opportunity_id("p", "p_v1", "turn:1", "f"));
    for other in [
        opportunity_id("q", "p_v1", "turn:1", "f"),
        opportunity_id("p", "p_v2", "turn:1", "f"),
        opportunity_id("p", "p_v1", "turn:2", "f"),
        opportunity_id("p", "p_v1", "turn:1", "g"),
        opportunity_id("p", "p_v1t", "urn:1", "f"),
    ] {
        assert_ne!(id, other);
    }
}

#[test]
fn message_key_keeps_two_messages_about_one_turn_apart() {
    let key = |request, stage| message_key(Some(request), Some(55), stage);
    assert_eq!(key(8, None).as_deref(), Some("request:8/turn:55"));
    let keys = [
        key(8, None),
        key(9, None),
        key(8, Some("plan")),
        key(8, Some("review")),
    ];
    for (at, one) in keys.iter().enumerate() {
        assert!(!keys[..at].contains(one), "{one:?}");
    }
    assert_eq!(
        message_key(Some(8), Some(0), None).as_deref(),
        Some("request:8")
    );
    assert_eq!(message_key(None, Some(55), None), None);
}

#[test]
fn is_the_same_decision_finds_the_turn_in_a_longer_key() {
    assert!(is_the_same_decision("turn:55", "turn:55"));
    assert!(is_the_same_decision(
        "turn:55",
        "request:8/turn:55/stage:ab"
    ));
    assert!(!is_the_same_decision("turn:5", "request:8/turn:55"));
    assert!(!is_the_same_decision(
        "session:4/facts:f",
        "session:4/facts:g"
    ));
}
