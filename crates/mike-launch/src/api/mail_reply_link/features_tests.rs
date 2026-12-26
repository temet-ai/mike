use chrono::{DateTime, Duration};
use uuid::Uuid;

use super::*;

fn candidate(id: u128, minutes: i64, body: &str, new: bool) -> Candidate {
    Candidate {
        id: Uuid::from_u128(id),
        queued_at: DateTime::UNIX_EPOCH + Duration::minutes(minutes),
        body: body.to_owned(),
        came_after_last_sent: new,
    }
}

#[test]
fn references_are_issue_numbers_hashes_and_paths() {
    for word in ["#718", "d08fa2c93", "src/a.rs", "plan.md"] {
        assert!(is_reference(word), "{word}");
    }
    for word in ["#", "defaced", "718", "parser", "e.g"] {
        assert!(!is_reference(word), "{word}");
    }
}

#[test]
fn what_only_one_message_says_counts_for_that_message() {
    let found = of_choice(
        &Reply {
            id: None,
            body: "The parser in src/parse.rs is fixed.",
            written_at: DateTime::UNIX_EPOCH + Duration::minutes(12),
        },
        &[
            candidate(1, 0, "Please fix the parser in src/parse.rs", false),
            candidate(2, 10, "Is the gate green?", true),
        ],
    );
    assert_eq!(found["opt/m1/own_references"], 0.2);
    assert_eq!(found["opt/m2/own_references"], 0.0);
    assert_eq!(found["opt/m1/newest"], 0.0);
    assert_eq!(found["opt/m2/newest"], 1.0);
    assert_eq!(found["opt/m1/back"], 0.125);
    assert_eq!(found["opt/m2/before_newest"], 0.0);
    assert_eq!(found["opt/m2/after_last_sent"], 1.0);
    let own = found["opt/m1/own_words"].as_f64().unwrap_or_default();
    assert!(own > 0.0);
    assert_eq!(found["opt/none/none"], 1.0);
    assert_eq!(found["opt/none/none_nothing_new"], 0.0);
    assert_eq!(found["opt/none/none_own_references"], 0.2);
    let since = found["opt/none/none_since_newest"].as_f64();
    assert!(since.is_some_and(|since| (since - 121_f64.ln() / 12.0).abs() < 1e-9));
}
