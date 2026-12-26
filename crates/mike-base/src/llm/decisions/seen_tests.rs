use chrono::DateTime;

use super::*;

#[test]
fn what_was_seen_carries_the_keys_and_the_answer_of_its_example() {
    let example = NewExample {
        point: "thread_pick".to_owned(),
        variant: "thread_pick_v3".to_owned(),
        axis: "thread".to_owned(),
        item_key: "ask:1".to_owned(),
        group_key: "session:1".to_owned(),
        session_id: Some(1),
        decided_at: DateTime::UNIX_EPOCH,
        available_at: DateTime::UNIX_EPOCH,
        features: json!({}),
        target: "ui-polish".to_owned(),
        incumbent: None,
        ask: None,
        writer: "session".to_owned(),
        source: "thread_opened".to_owned(),
        source_version: 2,
        source_key: "tool_use:1".to_owned(),
    };
    let seen = as_seen(&example, json!({ "offered": true }));
    assert_eq!(seen["value"], "ui-polish");
    assert_eq!(seen["item_key"], "ask:1");
    assert_eq!(seen["state"], "settled");
    assert_eq!(seen["assisted"], false);
    assert_eq!(seen["source_version"], 2);
    assert_eq!(seen["detail"]["offered"], true);
}
