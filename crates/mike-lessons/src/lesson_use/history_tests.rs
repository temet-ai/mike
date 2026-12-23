use chrono::{DateTime, Duration, Utc};

use super::{JudgedSupply, labelled};
use crate::lesson_cache::UseRecord;

fn supply(session: i64, hours: i64, verdict: &str) -> JudgedSupply {
    JudgedSupply {
        lesson_id: 1,
        session_id: session,
        supplied_at: DateTime::<Utc>::UNIX_EPOCH + Duration::hours(hours),
        chosen: true,
        score: Some(0.3),
        situation_score: None,
        fan: Some(2),
        by_words: None,
        verdict: verdict.to_owned(),
        by_jev: true,
    }
}

fn records(judged: &[JudgedSupply]) -> Vec<UseRecord> {
    labelled(judged)
        .iter()
        .map(|row| row.inputs.record)
        .collect()
}

fn record(judged: u32, applicable: u32, used: u32) -> UseRecord {
    UseRecord {
        judged: judged.into(),
        applicable: applicable.into(),
        used: used.into(),
    }
}

#[test]
fn record_at_a_supply_counts_only_verdicts_of_earlier_supplies() {
    let judged = [
        supply(1, 0, "used"),
        supply(2, 10, "not_applicable"),
        supply(3, 20, "ignored"),
    ];
    assert_eq!(
        records(&judged),
        [record(0, 0, 0), record(1, 1, 1), record(2, 1, 1)]
    );
}

#[test]
fn record_at_a_supply_leaves_out_a_verdict_not_yet_written_by_then() {
    let judged = [supply(1, 0, "used"), supply(2, 1, "used")];
    assert_eq!(records(&judged), [record(0, 0, 0), record(0, 0, 0)]);
}

#[test]
fn record_counts_a_session_once_however_often_the_lesson_was_supplied_to_it() {
    let judged = [
        supply(1, 0, "not_applicable"),
        supply(1, 5, "used"),
        supply(1, 10, "used"),
        supply(2, 20, "ignored"),
    ];
    assert_eq!(records(&judged).last(), Some(&record(1, 1, 1)));
}

#[test]
fn standing_supply_adds_to_the_record_and_is_not_a_row_to_fit() {
    let standing = JudgedSupply {
        chosen: false,
        score: None,
        ..supply(1, 0, "used")
    };
    let judged = [standing, supply(2, 10, "not_applicable")];
    let rows = labelled(&judged);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].inputs.record, record(1, 1, 1));
    assert!(!rows[0].used && !rows[0].applicable && rows[0].by_jev);
}

#[test]
fn labelled_rows_of_many_lessons_are_in_order_of_supply() {
    let other = JudgedSupply {
        lesson_id: 9,
        ..supply(1, 5, "used")
    };
    let judged = [supply(1, 10, "used"), other, supply(2, 0, "used")];
    let at: Vec<_> = labelled(&judged)
        .iter()
        .map(|row| row.supplied_at)
        .collect();
    assert!(at.is_sorted(), "{at:?}");
}

#[test]
fn old_supply_of_a_lesson_with_a_poor_record_is_not_taken_for_shared_words() {
    let scored = |session: i64, score: f64| JudgedSupply {
        score: Some(score),
        ..supply(session, session * 10, "ignored")
    };
    let mut judged: Vec<_> = (1..=8).map(|session| scored(session, 0.7)).collect();
    judged.extend([scored(9, 0.13), scored(10, 0.02)]);
    let by_words: Vec<bool> = labelled(&judged)
        .iter()
        .map(|row| row.inputs.by_words)
        .collect();
    assert_eq!(by_words[8..], [false, true]);
    assert!(!by_words[0]);
}
