use chrono::{DateTime, Duration, Utc};

use super::{MeantRow, of_meant};

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

fn earlier(nth: i64, message: &str, later: &str) -> MeantRow {
    MeantRow {
        later_turn_id: 90,
        later_at: at(90),
        later_message: later.to_owned(),
        session_id: 3,
        turn_id: 80 - nth * 10,
        decided_at: at(80 - nth * 10),
        message: message.to_owned(),
        nth,
        answered_turn_id: 79 - nth * 10,
        previous_reply: Some("The migration is written.".to_owned()),
        has_picture: false,
        interrupted: false,
        checks_failed: 0,
        tool_errors: 0,
        group_key: "session:3".to_owned(),
    }
}

fn found(rows: &[MeantRow]) -> Vec<(String, String)> {
    of_meant(rows)
        .into_iter()
        .map(|example| (example.item_key, example.target))
        .collect()
}

#[test]
fn of_meant_labels_the_earlier_message_the_operator_points_at() {
    let later = "I said use the postgres container";
    let rows = [
        earlier(1, "ok do it then", later),
        earlier(2, "use the postgres container for this", later),
    ];
    assert_eq!(found(&rows), [("turn:59".to_owned(), "false".to_owned())]);
    let example = &of_meant(&rows)[0];
    assert_eq!((example.decided_at, example.available_at), (at(60), at(90)));
    let ask = example.ask.clone().unwrap_or_default();
    assert!(!ask["state"].to_string().contains("I said"));
    assert_eq!(ask["origins"].as_array().map(Vec::len), Some(3));
}

#[test]
fn of_meant_a_nudge_is_the_message_right_before() {
    let later = "I only asked for a status";
    let rows = [
        earlier(1, "so where are we with it", later),
        earlier(2, "where is it", later),
    ];
    assert_eq!(found(&rows), [("turn:69".to_owned(), "true".to_owned())]);
    let long = "x ".repeat(100);
    assert!(found(&[earlier(1, &long, later)]).is_empty());
}

#[test]
fn of_meant_leaves_out_what_two_messages_fit_and_what_a_rule_answers() {
    let later = "I said use the postgres container";
    let twice = [
        earlier(1, "use the postgres container", later),
        earlier(2, "the postgres container, please", later),
    ];
    assert!(found(&twice).is_empty());
    let by_rule = earlier(1, "continue", "i just meant continue");
    assert!(found(&[by_rule]).is_empty());
}
