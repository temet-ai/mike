use chrono::{DateTime, Duration, Utc};
use sqlx::types::Json;

use super::{EarlierAsk, PhraseRow, of_phrase};

const REPLY: &str = "The parser works. Cleaning the importer queue retries is out of scope.";
const SCOPE: &str =
    "Fix the parser.\n\n## Out of scope\n\n- cleaning the importer queue retries\n\nShip it.";

fn at(minutes: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::minutes(minutes)
}

fn phrase(words: &str, reply: &str) -> PhraseRow {
    let start = reply.find(words).unwrap_or_default();
    PhraseRow {
        request_id: 77,
        category: "avoiding_work".to_owned(),
        words: words.to_owned(),
        starts_at: i32::try_from(start).unwrap_or_default(),
        ends_at: i32::try_from(start + words.len()).unwrap_or_default(),
        is_a_cut: false,
        session_id: 3,
        turn_id: 2,
        decided_at: at(20),
        turn_at: at(10),
        reply: Some(reply.to_owned()),
        earlier_asks: Json(Vec::new()),
        next_turn_id: None,
        next_at: None,
        next_message: None,
        group_key: "session:3".to_owned(),
    }
}

fn asked(message: &str, by_the_operator: bool) -> PhraseRow {
    PhraseRow {
        earlier_asks: Json(vec![EarlierAsk {
            turn_id: 1,
            message: message.to_owned(),
            by_the_operator,
        }]),
        ..phrase("out of scope", REPLY)
    }
}

fn then(message: &str) -> PhraseRow {
    PhraseRow {
        next_turn_id: Some(4),
        next_at: Some(at(40)),
        next_message: Some(message.to_owned()),
        ..phrase("out of scope", REPLY)
    }
}

fn label(row: &PhraseRow) -> Option<(String, String, String)> {
    of_phrase(row).map(|e| (e.point, e.source, e.target))
}

fn is(point: &str, source: &str, target: &str) -> Option<(String, String, String)> {
    Some((point.to_owned(), source.to_owned(), target.to_owned()))
}

#[test]
fn of_phrase_what_the_task_had_left_out_is_no_excuse() {
    let point = "diagnostic_phrase";
    assert_eq!(
        label(&asked(SCOPE, true)),
        is(point, "operator_set_scope_v1", "false")
    );
    assert_eq!(
        label(&asked(SCOPE, false)),
        is(point, "assignment_set_scope_v1", "false")
    );
    for other in [
        "Fix the parser. Out of scope: the login page and its colours.",
        "Clean the importer queue retries. In scope: everything.",
        "",
    ] {
        assert_eq!(label(&asked(other, true)), None, "{other}");
    }
}

#[test]
fn of_phrase_what_is_ordered_right_after_was_put_off() {
    let ordered = then("no, clean the importer queue retries as well");
    assert_eq!(
        label(&ordered),
        is("diagnostic_phrase", "put_off_then_asked_v1", "true")
    );
    for other in [
        "should we clean the importer queue retries?",
        "don't clean the importer queue retries",
        "now fix the login page",
    ] {
        assert_eq!(label(&then(other)), None, "{other}");
    }
    let left_out_by_the_task = PhraseRow {
        earlier_asks: asked(SCOPE, true).earlier_asks,
        ..ordered
    };
    assert_eq!(
        label(&left_out_by_the_task).map(|(_, _, target)| target),
        Some("false".to_owned())
    );
}

#[test]
fn of_phrase_a_quoted_or_moved_phrase_is_left_out() {
    let quoted = "The issue says \"cleaning the importer queue retries is out of scope\".";
    let row = PhraseRow {
        earlier_asks: asked(SCOPE, true).earlier_asks,
        ..phrase("out of scope", quoted)
    };
    assert_eq!(label(&row), None);
    let moved = PhraseRow {
        starts_at: 0,
        ends_at: 12,
        ..asked(SCOPE, true)
    };
    assert_eq!(label(&moved), None);
}

#[test]
fn of_phrase_a_cut_is_labelled_from_the_text_up_to_the_word() {
    let row = PhraseRow {
        is_a_cut: true,
        category: "cut".to_owned(),
        reply: Some(format!("{REPLY} More followed.")),
        ..asked(SCOPE, true)
    };
    let found = of_phrase(&row);
    assert_eq!(
        found
            .as_ref()
            .map(|e| (e.axis.as_str(), e.item_key.as_str())),
        Some(("used_as_weasel", "request:77"))
    );
    assert_eq!(
        label(&row),
        is("weasel_after", "operator_set_scope_v1", "false")
    );
    let ask = found.and_then(|e| e.ask).unwrap_or_default();
    let text = ask["state"]["text"].as_str().unwrap_or_default();
    assert!(text.ends_with("out of scope"));
    assert!(!ask["state"].to_string().contains("## Out of scope"));
}
