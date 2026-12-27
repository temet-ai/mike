use super::evidence::{Evidence, KeptBack, READ_BY_A_SESSION, Reading};
use super::examples::{examples, records_at};
use super::test_data::{at, evidence, kept_back, read_by_a_session, receipt, supply};
use crate::lesson_cache::{SelectionInputs, UseRecord};

const LESSON: i64 = 7;
const LONG_AFTER: i64 = 10_000;
const ONE_USE: UseRecord = UseRecord {
    judged: 1,
    applicable: 1,
    told: 1,
    used: 1,
};

fn seen_by(evidence: &Evidence, item: i64) -> Option<UseRecord> {
    let found = examples(evidence, at(LONG_AFTER));
    let row = found.iter().find(|row| row.item_id == item)?;
    Some(row.inputs.record)
}

#[test]
fn a_reading_about_the_work_alone_says_nothing_of_a_lesson_for_one_situation() {
    let read = |about, asked, comes_up| Reading {
        about_the_work: about,
        asked_situation: Some(asked),
        comes_up,
    };
    let (yes, no) = (Some(true), Some(false));
    for (reading, whenever, for_one_situation) in [
        (read(yes, false, None), yes, None),
        (read(no, false, None), no, None),
        (read(yes, true, None), None, None),
        (read(no, true, None), None, None),
        (read(yes, true, yes), yes, yes),
        (read(yes, true, no), no, no),
        (read(no, true, no), no, no),
        (read(no, true, yes), None, None),
        (read(None, true, yes), None, None),
    ] {
        assert_eq!(reading.applied(false), whenever, "{reading:?}");
        assert_eq!(reading.applied(true), for_one_situation, "{reading:?}");
    }
}

fn read_live(candidate: i64, situational: bool, comes_up: Option<bool>) -> KeptBack {
    let inputs = SelectionInputs {
        situational,
        ..SelectionInputs::default()
    };
    KeptBack {
        applied: None,
        source: READ_BY_A_SESSION.to_owned(),
        reading: Reading {
            about_the_work: Some(true),
            asked_situation: Some(situational),
            comes_up,
        },
        recorded: Some(inputs.flat()),
        ..kept_back(candidate, LESSON, candidate, (10 + candidate, true))
    }
}

#[test]
fn a_live_hold_that_only_a_session_read_only_trains() {
    let mut given = evidence(&[]);
    given.kept_back = vec![
        read_live(1, false, None),
        read_live(2, true, None),
        read_live(3, true, Some(false)),
        kept_back(4, LESSON, 4, (14, true)),
    ];
    let found = examples(&given, at(LONG_AFTER));
    let cases: Vec<_> = found
        .iter()
        .map(|row| (row.item_id, row.said.applied, row.only_trains))
        .collect();
    assert_eq!(
        cases,
        [
            (-1, Some(true), true),
            (-3, Some(false), true),
            (-4, Some(true), false)
        ]
    );
    assert!(found[0].is_a_reading() && !found[2].is_a_reading());
    assert!(found.iter().all(|row| row.said.used.is_none()));
}

#[test]
fn an_old_hold_that_only_a_session_read_only_trains_and_is_in_no_record() {
    let old = |item: i64, lesson: &str| {
        let mut old = supply(item, LESSON, -item, 10);
        (old.stayed_back, old.kept_back_are_read) = (true, true);
        old.lesson = lesson.to_owned();
        old
    };
    let read = |item| read_by_a_session(receipt(item, "applied", 11), (true, false, None));
    let given = evidence(&[
        (old(-3, "Run `scripts/cx` for every build"), read(-3)),
        (old(-4, "When building, run `scripts/cx`"), read(-4)),
        (supply(1, LESSON, 9, 50), receipt(1, "used", 51)),
    ]);
    let found = examples(&given, at(LONG_AFTER));
    let ids: Vec<i64> = found.iter().map(|row| row.item_id).collect();
    assert_eq!(
        ids,
        [-3, 1],
        "the second is for one situation that nobody read"
    );
    assert!(found[0].only_trains && found[0].is_a_reading());
    assert_eq!(seen_by(&given, 1), Some(UseRecord::default()));
    assert_eq!(records_at(&given, at(LONG_AFTER))[0].record, ONE_USE);
}

#[test]
fn a_reading_that_came_by_as_a_supply_is_never_history() {
    let read = read_by_a_session(receipt(1, "used", 11), (true, false, None));
    let given = evidence(&[
        (supply(1, LESSON, 1, 10), read),
        (supply(2, LESSON, 2, 50), receipt(2, "used", 51)),
    ]);
    assert_eq!(seen_by(&given, 2), Some(UseRecord::default()));
    assert_eq!(records_at(&given, at(LONG_AFTER))[0].record, ONE_USE);
}
