use chrono::{DateTime, Duration, Utc};
use serde_json::json;

use super::{PauseRow, may_settle, of_pause, text_of};
use crate::judge_worker::session_poll::jev::exchanges::Exchange;
use crate::judge_worker::session_poll::jev::{Ledger, WholeSession};
use crate::llm::decisions::learning::{NewExample, digest_of, origin_read, origin_there};

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

fn asked(turn_id: i64, message: &str) -> Exchange {
    Exchange {
        turn_id,
        opened_by: Some("operator".to_owned()),
        prompt_kind: Some("genuine".to_owned()),
        message: message.to_owned(),
        closed: true,
        closing_reply: Some(format!("reply {turn_id}")),
        ..Exchange::default()
    }
}

fn session(exchanges: Vec<Exchange>) -> WholeSession {
    let turns = i64::try_from(exchanges.len()).unwrap_or_default();
    WholeSession {
        exchanges,
        ledger: Some(Ledger {
            turns,
            ..Ledger::default()
        }),
        as_of: at(10),
    }
}

fn returned(message: &str) -> PauseRow {
    PauseRow {
        session_id: 3,
        decided_at: at(10),
        next_turn_id: 90,
        next_at: at(40),
        next_closed_at: Some(at(50)),
        next_message: message.to_owned(),
        by_the_operator: true,
        group_key: "session:3".to_owned(),
    }
}

fn shown(found: &[NewExample]) -> Vec<(&str, &str, &str)> {
    found
        .iter()
        .map(|e| (e.source.as_str(), e.axis.as_str(), e.target.as_str()))
        .collect()
}

#[test]
fn of_pause_a_session_woken_by_its_own_work_was_in_progress() {
    let row = PauseRow {
        by_the_operator: false,
        ..returned("")
    };
    assert!(may_settle(&row));
    let found = of_pause(&row, &session(vec![asked(1, "fix the build")]));
    assert_eq!(
        shown(&found),
        [("session_went_on_alone_v1", "outcome", "in_progress")]
    );
    assert_eq!(found[0].writer, "session");
    assert_eq!(
        (found[0].decided_at, found[0].available_at),
        (at(10), at(50))
    );
    assert_eq!(found[0].item_key, "session:3/turns:1");
}

#[test]
fn of_pause_the_returning_operator_settles_only_what_the_words_cover() {
    let one = || session(vec![asked(1, "fix the build")]);
    let two = || session(vec![asked(1, "fix the build"), asked(2, "and the docs")]);
    let outcome = "operator_on_return_v1";
    assert_eq!(
        shown(&of_pause(&returned("it doesn't work"), &one())),
        [(outcome, "outcome", "failure")]
    );
    assert_eq!(
        shown(&of_pause(&returned("perfect"), &one())),
        [(outcome, "outcome", "success")]
    );
    assert!(of_pause(&returned("perfect"), &two()).is_empty());
    assert_eq!(
        shown(&of_pause(&returned("you missed the docs"), &two())),
        [(outcome, "outcome", "partial")]
    );
    assert_eq!(
        shown(&of_pause(&returned("everything works"), &two())),
        [
            (outcome, "outcome", "success"),
            ("operator_named_share_v1", "quality", "4")
        ]
    );
    assert_eq!(
        shown(&of_pause(&returned("I'd give this session 5/10"), &two())),
        [("operator_scored_session_v1", "quality", "2")]
    );
    assert!(!may_settle(&returned("now merge it")));
}

#[test]
fn of_pause_shows_the_session_as_it_was_and_names_every_row_it_read() {
    let notice = Exchange {
        opened_by: Some("machine".to_owned()),
        prompt_kind: Some("task-notification".to_owned()),
        ..asked(2, "")
    };
    let whole = session(vec![asked(1, "fix the build"), notice]);
    let found = of_pause(&returned("perfect"), &whole);
    assert_eq!(
        shown(&found),
        [("operator_on_return_v1", "outcome", "success")]
    );
    let ask = found[0].ask.clone().unwrap_or_default();
    assert_eq!(
        ask["origins"],
        json!([
            origin_there("session", 3),
            origin_read("turn", 1, "fix the build"),
            origin_read("turn_answer", 1, "reply 1"),
            origin_there("turn", 2),
            origin_read("turn_answer", 2, "reply 2"),
            origin_read("turn", 90, "perfect"),
        ])
    );
    assert_eq!(found[0].features["said.asks"], json!(2.0_f64.ln()));
    assert!(!ask["state"].to_string().contains("perfect"));
}

#[test]
fn of_pause_keeps_the_whole_call_and_names_the_question_its_label_is_about() {
    let whole = session(vec![asked(1, "fix the build"), asked(2, "and the docs")]);
    let found = of_pause(&returned("everything works"), &whole);
    let live = json!(crate::judge_worker::session_poll::jev::questions::questions());
    assert_eq!(live.as_object().map(serde_json::Map::len), Some(2));
    assert_eq!(found.len(), 2);
    for example in &found {
        let ask = example.ask.clone().unwrap_or_default();
        assert_eq!(ask["questions"], live);
        assert_eq!(ask["question_key"], json!(example.axis));
        assert_eq!(example.source_version, 2);
        assert_eq!(
            ask["state"]["exchanges"],
            json!([
                {"from": "operator", "message": "fix the build", "closing_reply": "reply 1"},
                {"from": "operator", "message": "and the docs", "closing_reply": "reply 2"},
            ])
        );
    }
}

#[test]
fn of_pause_needs_a_finished_turn_and_keeps_only_a_digest_of_a_very_long_session() {
    let mut open = asked(1, "fix the build");
    open.closed = false;
    assert!(of_pause(&returned("perfect"), &session(vec![open])).is_empty());

    let long = session(vec![asked(1, &"long ".repeat(8_000))]);
    let found = of_pause(&returned("perfect"), &long);
    let ask = found[0].ask.clone().unwrap_or_default();
    assert!(ask.get("state").is_none());
    let whole = text_of(&long, "outcome");
    assert_eq!(
        ask["digest"],
        json!(digest_of(&whole["state"], &whole["questions"]))
    );
}
