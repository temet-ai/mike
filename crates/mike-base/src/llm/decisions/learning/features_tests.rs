use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::{features_of, words_of};

fn turned_round(value: &Value) -> Value {
    match value {
        Value::Object(fields) => {
            let fields = fields.iter().rev();
            Value::Object(fields.map(|(k, v)| (k.clone(), turned_round(v))).collect())
        }
        Value::Array(items) => items.iter().map(turned_round).collect(),
        other => other.clone(),
    }
}

fn words(numbers: &Value, name: &str) -> BTreeSet<String> {
    let start = format!("{name}~");
    let names = numbers.as_object().into_iter().flat_map(Map::keys);
    names
        .filter(|one| one.starts_with(&start))
        .cloned()
        .collect()
}

fn dialogue() -> Value {
    json!({
        "recent_turns": ["please push it", "I pushed the branch", "that is wrong"],
        "messages": [
            {"id": "m1", "role": "user", "body": "deploy the release"},
            {"id": "m2", "role": "assistant", "body": "the release waits"},
        ],
        "file_1": {"age": 1},
        "file_2": {"age": 9},
        "kind": "rule",
    })
}

#[test]
fn features_are_the_same_whatever_order_the_keys_come_in() {
    let state = dialogue();
    let other = turned_round(&state);
    assert_eq!(
        features_of("message_1", &state),
        features_of("message_1", &other)
    );
    let both = json!({"old": {"7": {"uses": 1}}, "new": {"7": {"uses": 9}}});
    assert_eq!(
        features_of("lesson_7", &both),
        features_of("lesson_7", &turned_round(&both))
    );
}

#[test]
fn features_of_a_dialogue_hold_its_words_and_how_many_turns_have_them() {
    let numbers = features_of("reaction", &dialogue());
    assert_eq!(words(&numbers, "recent_turns").len(), 9);
    let the = words_of("messages.body", ["the"]);
    let name = the.keys().next().cloned().unwrap_or_default();
    assert_eq!(numbers[&name], 1.0, "both messages have the word");
    let deploy = words_of("messages.body", ["deploy"]);
    let name = deploy.keys().next().cloned().unwrap_or_default();
    assert_eq!(numbers[&name], 0.5);
}

#[test]
fn features_never_hold_a_text_itself() {
    let state = json!({
        "asked_by": "Leslie",
        "token": "sample-4f9a",
        "path": "/home/someone/secret",
        "turns": ["Leslie said hello", "key AKIA4F9A8B7C"],
    });
    let written = features_of("reaction", &state).to_string().to_lowercase();
    for part in ["leslie", "4f9a", "someone", "secret", "hello", "akia"] {
        assert!(!written.contains(part), "{part} in {written}");
    }
}

#[test]
fn features_from_the_caller_leave_the_texts_to_the_caller() {
    let mut state = dialogue();
    let mut own = words_of("asked", ["please push it"]);
    own.insert("turns".to_owned(), json!(3));
    state["_learning"] = json!({ "reaction": own.clone() });
    assert_eq!(features_of("reaction", &state), Value::Object(own));
}

#[test]
fn words_of_no_text_or_only_numbers_is_nothing() {
    assert!(words_of("asked", []).is_empty());
    assert!(words_of("asked", ["", "42 c0ffee 7"]).is_empty());
}

#[test]
fn features_of_very_many_texts_stay_within_what_an_example_may_hold() {
    let alphabet = "abcdefghijklmnopqrstuvwxyz";
    let long: Vec<String> = alphabet
        .chars()
        .flat_map(|one| alphabet.chars().map(move |other| format!("{one}{other}")))
        .collect();
    let fields = alphabet
        .chars()
        .map(|name| (name.to_string(), json!(long.join(" "))));
    let mut state = json!({ "cases": [{"id": 7, "said": "the one that was asked about"}] });
    state
        .as_object_mut()
        .into_iter()
        .for_each(|all| all.extend(fields.clone()));
    let numbers = features_of("case_7", &state);
    let count = numbers.as_object().map_or(0, Map::len);
    assert!((2048..4096).contains(&count), "{count}");
    assert_eq!(
        words(&numbers, "item.said").len(),
        6,
        "the item itself comes first"
    );
}

#[test]
fn role_and_order_matter_but_case_and_repetition_do_not() {
    let text = "please do ship";
    let extract = |s: &str| words_of("asked", [s]);
    let first = extract(text);
    assert_eq!(first, extract("PLEASE DO SHIP. Please do ship"));
    let a = Value::Object(first.clone());
    let b = Value::Object(extract("ship do please"));
    assert_eq!(words(&a, "asked"), words(&b, "asked"));
    for (role, count) in [("ng2.asked", 2), ("ng3.asked", 1)] {
        let keys = words(&a, role);
        assert_eq!(keys.len(), count);
        assert_ne!(keys, words(&b, role));
        let several = words_of("asked", [text, ""]);
        assert!(keys.iter().all(|name| several[name] == 0.5));
    }
    assert!(first.keys().all(|key| !key.contains("ship")));
    let reply = words_of("reply", [text]);
    assert!(first.keys().all(|name| !reply.contains_key(name)));
}

#[test]
fn phrases_stop_at_a_new_message_sentence_or_identifier() {
    let singles = words_of("request", ["test", "passed"]);
    assert_eq!(singles.len(), 2);
    for text in [
        "test. Passed",
        "test\npassed",
        "test v19 passed",
        "test 7 passed",
    ] {
        assert_eq!(words_of("request", [text]).len(), 2);
    }
    assert!(
        words_of("request", ["I ran a check"])
            .keys()
            .any(|key| key.starts_with("ng3."))
    );
}

#[test]
fn single_letters_cannot_extend_the_phrase_budget_or_displace_unigrams() {
    let text = "I ".repeat(400);
    let full = format!("{text}ready to deploy");
    let mut expected = words_of("r", [text.as_str()]);
    let original = words_of("r", ["ready to deploy"]);
    expected.extend(
        original
            .into_iter()
            .filter(|(key, _)| key.starts_with("r~")),
    );
    assert_eq!(words_of("r", [full.as_str()]), expected);
}
