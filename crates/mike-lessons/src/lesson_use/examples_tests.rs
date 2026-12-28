use super::super::evidence::{LeftOutCase, Rewrite};
use super::super::test_data::{at, evidence, kept_back, receipt, supply};
use super::*;
use crate::lesson_cache::UseRecord;

const LESSON: i64 = 7;
const LONG_AFTER: i64 = 10_000;

fn record(judged: i64, applicable: i64, used: i64) -> UseRecord {
    UseRecord {
        judged,
        applicable,
        told: applicable,
        used,
    }
}

fn record_of(evidence: &Evidence, item: i64) -> Option<UseRecord> {
    examples(evidence, at(LONG_AFTER))
        .iter()
        .find(|example| example.item_id == item)
        .map(|example| example.inputs.record)
}

#[test]
fn a_verdict_counts_from_when_it_was_known_not_from_two_hours_after_the_supply() {
    let known_late = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "used", 30)),
        (supply(2, LESSON, 2, 10), receipt(2, "used", 11)),
        (supply(3, LESSON, 3, 40), receipt(3, "ignored", 41)),
    ]);
    assert_eq!(record_of(&known_late, 2), Some(record(0, 0, 0)));
    assert_eq!(record_of(&known_late, 3), Some(record(2, 2, 2)));
}

#[test]
fn an_event_after_a_supply_changes_none_of_its_inputs() {
    let before = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "used", 1)),
        (supply(2, LESSON, 2, 10), receipt(2, "ignored", 11)),
    ]);
    let mut after = before.clone();
    after.supplies.push(supply(3, LESSON, 3, 5));
    after.receipts.push(receipt(3, "used", 12));
    after.rewrites.push(Rewrite {
        newer: LESSON,
        older: 99,
        since: at(12),
    });
    after.supplies.push(supply(4, 99, 4, 1));
    after.receipts.push(receipt(4, "used", 2));
    let first_two = |evidence: &Evidence| {
        let mut rows = examples(evidence, at(LONG_AFTER));
        rows.retain(|example| example.item_id <= 2);
        rows
    };
    assert_eq!(first_two(&before), first_two(&after));
    assert_eq!(
        manifest(&first_two(&before)),
        manifest(&first_two(&after)),
        "the same inputs have the same hash"
    );
}

#[test]
fn the_same_evidence_in_another_order_gives_the_same_examples() {
    let rows: Vec<_> = (1..40)
        .map(|n| {
            let verdict =
                ["used", "ignored", "not_applicable"][usize::try_from(n % 3).unwrap_or(0)];
            (
                supply(n, n % 4, n % 11, n * 3),
                receipt(n, verdict, n * 3 + n % 7),
            )
        })
        .collect();
    let forward = evidence(&rows);
    let backward = evidence(&rows.into_iter().rev().collect::<Vec<_>>());
    let found = examples(&forward, at(LONG_AFTER));
    assert_eq!(found, examples(&backward, at(LONG_AFTER)));
    assert_eq!(found.len(), 39);
}

#[test]
fn a_session_counts_once_for_a_lesson_however_often_it_got_it() {
    let twice = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "not_applicable", 1)),
        (supply(2, LESSON, 1, 2), receipt(2, "used", 3)),
        (supply(3, LESSON, 1, 4), receipt(3, "used", 5)),
        (supply(4, LESSON, 2, 20), receipt(4, "ignored", 21)),
    ]);
    assert_eq!(record_of(&twice, 4), Some(record(1, 1, 1)));
}

#[test]
fn the_sixth_judged_session_makes_a_lesson_warm_and_only_once_its_verdict_is_served() {
    let mut rows: Vec<_> = (1..=6)
        .map(|n| (supply(n, LESSON, n, n), receipt(n, "used", 10 * n)))
        .collect();
    rows.push((supply(7, LESSON, 7, 60), receipt(7, "used", 70)));
    rows.push((supply(8, LESSON, 8, 61), receipt(8, "used", 71)));
    let evidence = evidence(&rows);
    let warm = |item| record_of(&evidence, item).map(UseRecord::is_warm);
    assert_eq!((warm(7), warm(8)), (Some(false), Some(true)));
    assert_eq!(record_of(&evidence, 7).map(|known| known.judged), Some(5));
}

#[test]
fn a_verdict_that_another_replaced_counts_until_then_and_not_after() {
    let mut changed = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "used", 1)),
        (supply(2, LESSON, 2, 10), receipt(2, "used", 11)),
        (supply(3, LESSON, 3, 30), receipt(3, "used", 31)),
    ]);
    changed.receipts[0].superseded_at = Some(at(20));
    changed.receipts.push(ReceiptRow {
        revision: 2,
        ..receipt(1, "not_applicable", 20)
    });
    assert_eq!(record_of(&changed, 2), Some(record(1, 1, 1)));
    assert_eq!(record_of(&changed, 3), Some(record(2, 1, 1)));
    let target = examples(&changed, at(LONG_AFTER))
        .first()
        .map(|example| (example.said.applied, example.revision));
    assert_eq!(target, Some((Some(false), 2)));
}

#[test]
fn a_withdrawn_verdict_leaves_no_example_and_no_history() {
    let mut withdrawn = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "used", 1)),
        (supply(2, LESSON, 2, 30), receipt(2, "used", 31)),
    ]);
    withdrawn.receipts[0].superseded_at = Some(at(20));
    assert_eq!(record_of(&withdrawn, 1), None);
    assert_eq!(record_of(&withdrawn, 2), Some(record(0, 0, 0)));
}

#[test]
fn a_supply_whose_request_is_lost_is_no_example_and_still_counts_as_history() {
    let delivered = Supply {
        prompt: Some("Another Claude session sent a message:\nship it\n\nSay when.".to_owned()),
        ..supply(1, LESSON, 1, 0)
    };
    let beside_a_later_one = |first: &Supply| {
        let evidence = evidence(&[
            (first.clone(), receipt(1, "used", 1)),
            (supply(2, LESSON, 2, 30), receipt(2, "used", 31)),
        ]);
        (record_of(&evidence, 1), record_of(&evidence, 2))
    };
    let history = Some(record(1, 1, 1));
    assert_eq!(beside_a_later_one(&delivered), (None, history));

    let with_its_request = Supply {
        asked_request: Some("ship it\n\nSay when.".to_owned()),
        ..delivered.clone()
    };
    let with_its_inputs = Supply {
        recorded: Some(SelectionInputs::default().flat()),
        ..delivered
    };
    for known in [with_its_request, with_its_inputs] {
        assert_eq!(beside_a_later_one(&known), (Some(record(0, 0, 0)), history));
    }
}

#[test]
fn a_model_written_verdict_is_neither_a_target_nor_history() {
    let mut rows = vec![
        (supply(1, LESSON, 1, 0), receipt(1, "used", 1)),
        (supply(2, LESSON, 2, 30), receipt(2, "used", 31)),
    ];
    for writer in ["claude", "jev", "our_model", "mixed", "silence", "unknown"] {
        rows[0].1.writer = writer.to_owned();
        let evidence = evidence(&rows);
        assert_eq!(record_of(&evidence, 1), None, "{writer}");
        assert_eq!(record_of(&evidence, 2), Some(record(0, 0, 0)), "{writer}");
    }
}

#[test]
fn a_rewritten_lesson_has_the_older_texts_record_from_the_rewrite_on() {
    const NEWER: i64 = 8;
    let mut line = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "used", 1)),
        (supply(2, NEWER, 2, 10), receipt(2, "used", 11)),
        (supply(3, NEWER, 3, 30), receipt(3, "used", 31)),
    ]);
    line.rewrites.push(Rewrite {
        newer: NEWER,
        older: LESSON,
        since: at(20),
    });
    assert_eq!(record_of(&line, 2), Some(record(0, 0, 0)));
    assert_eq!(record_of(&line, 3), Some(record(2, 2, 2)));
    let live = records_at(&line, at(40));
    let newer = live.iter().find(|lesson| lesson.lesson_id == NEWER);
    assert_eq!(newer.map(|lesson| lesson.record), Some(record(3, 3, 3)));
}

#[test]
fn the_live_record_and_the_next_supply_know_the_same() {
    let mut rows: Vec<_> = (1..=8)
        .map(|n| {
            let mut given = supply(n, LESSON, n, n);
            given.state = Some(vec![n as f32, 1.0]);
            let verdict = if n % 2 == 0 { "used" } else { "ignored" };
            (given, receipt(n, verdict, n + 1))
        })
        .collect();
    let mut next = supply(9, LESSON, 9, 100);
    next.state = Some(vec![5.0, 1.0]);
    rows.push((next.clone(), receipt(9, "used", 101)));
    let evidence = evidence(&rows);
    let live = records_at(&evidence, at(100));
    let (Some(live), Some(replayed)) = (
        live.first(),
        examples(&evidence, at(LONG_AFTER)).pop().map(|e| e.inputs),
    ) else {
        panic!("no record");
    };
    assert_eq!(live.record, replayed.record);
    let state = next.state.unwrap_or_default();
    let score = crate::lesson_cache::situation::call_for(&live.situation, &state).score();
    assert!(score.is_some());
    assert_eq!(score.map(f64::from), replayed.situation);
}

#[test]
fn inputs_seen_at_the_decision_are_used_as_they_were() {
    let mut recorded = supply(1, LESSON, 1, 0);
    let seen = SelectionInputs {
        words_match: 0.123,
        record: record(9, 8, 7),
        ..SelectionInputs::default()
    };
    recorded.recorded = Some(seen.flat());
    let found = examples(
        &evidence(&[
            (recorded, receipt(1, "used", 1)),
            (supply(2, LESSON, 2, 5), receipt(2, "used", 6)),
        ]),
        at(LONG_AFTER),
    );
    assert_eq!(found[0].inputs, seen);
    assert_eq!((found[0].rebuilt, found[1].rebuilt), (false, true));
}

#[test]
fn a_lesson_that_applied_with_its_use_unknown_never_counts_as_not_used() {
    let unknown = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "applied", 1)),
        (supply(2, LESSON, 2, 10), receipt(2, "used", 11)),
        (supply(3, LESSON, 3, 20), receipt(3, "ignored", 21)),
    ]);
    let known = UseRecord {
        judged: 2,
        applicable: 2,
        told: 1,
        used: 1,
    };
    assert_eq!(record_of(&unknown, 3), Some(known));
    let said: Vec<_> = examples(&unknown, at(LONG_AFTER))
        .iter()
        .map(|example| (example.said.applied, example.said.used))
        .collect();
    assert_eq!(
        said,
        [None, Some(true), Some(false)].map(|used| (Some(true), used))
    );
}

#[test]
fn a_receipt_that_contradicts_itself_says_nothing() {
    let mut broken = evidence(&[(supply(1, LESSON, 1, 0), receipt(1, "used", 1))]);
    broken.receipts[0].applicable = Some(false);
    assert!(examples(&broken, at(LONG_AFTER)).is_empty());
}

#[test]
fn a_lesson_that_can_only_show_one_answer_teaches_its_use_and_not_whether_it_applied() {
    let mut one_sided = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "used", 1)),
        (supply(2, LESSON, 2, 10), receipt(2, "not_applicable", 11)),
        (supply(3, LESSON, 3, 20), receipt(3, "applied", 21)),
        (supply(4, LESSON, 4, 30), receipt(4, "used", 31)),
    ]);
    for receipt in &mut one_sided.receipts {
        receipt.both_ways = false;
    }
    let found = examples(&one_sided, at(LONG_AFTER));
    let said: Vec<_> = found
        .iter()
        .map(|example| (example.item_id, example.said.applied, example.said.used))
        .collect();
    assert_eq!(said, [(1, None, Some(true)), (4, None, Some(true))]);
    let record = found[1].inputs.record;
    assert_eq!((record.judged, record.applicable), (0, 0));
    assert_eq!((record.told, record.used), (1, 1));
}

#[test]
fn the_manifest_changes_with_the_revision_the_family_and_the_source_of_a_case() {
    let rows = examples(
        &evidence(&[(supply(1, LESSON, 1, 0), receipt(1, "used", 1))]),
        at(LONG_AFTER),
    );
    let with = |change: fn(&mut Example)| {
        let mut changed = rows.clone();
        change(&mut changed[0]);
        manifest(&changed)
    };
    let before = manifest(&rows);
    assert_eq!(with(|_| ()), before);
    let changed = [
        with(|row| row.revision += 1),
        with(|row| row.family_id += 1),
        with(|row| row.lesson_id += 1),
        with(|row| row.source_key.push('x')),
        with(|row| row.said.used = None),
        manifest(&[]),
    ];
    assert!(changed.iter().all(|digest| *digest != before));
}

#[test]
fn a_kept_record_that_counted_a_case_now_left_out_is_worked_out_again() {
    let kept = SelectionInputs {
        words_match: 0.7,
        situation: Some(0.9),
        record: UseRecord {
            judged: 2,
            applicable: 2,
            told: 2,
            used: 2,
        },
        ..SelectionInputs::default()
    };
    let mut later = supply(2, LESSON, 2, 20);
    later.recorded = Some(kept.flat());
    let mut given = evidence(&[
        (supply(1, LESSON, 1, 0), receipt(1, "used", 1)),
        (later, receipt(2, "used", 21)),
    ]);
    let mut inputs = |left_out: &[(i64, i64)]| {
        given.left_out = left_out
            .iter()
            .map(|(lesson_id, since)| LeftOutCase {
                lesson_id: *lesson_id,
                since: at(*since),
            })
            .collect();
        let found = examples(&given, at(100));
        found.last().map(|row| (row.inputs, row.rebuilt))
    };
    let as_kept = Some((kept, false));
    assert_eq!(inputs(&[]), as_kept);
    assert_eq!(inputs(&[(LESSON + 1, 2)]), as_kept, "another lesson");
    assert_eq!(inputs(&[(LESSON, 20)]), as_kept, "it was not known yet");
    let without = SelectionInputs {
        situation: None,
        record: UseRecord {
            judged: 1,
            applicable: 1,
            told: 1,
            used: 1,
        },
        ..kept
    };
    assert_eq!(inputs(&[(LESSON, 2)]), Some((without, true)));
}

#[test]
fn a_lesson_that_stayed_back_is_a_case_of_whether_it_applied_and_never_of_its_use() {
    let mut given = evidence(&[(supply(1, LESSON, 1, 20), receipt(1, "used", 21))]);
    given.kept_back = vec![
        kept_back(1, LESSON, 2, (10, true)),
        kept_back(2, LESSON, 3, (30, false)),
    ];
    let found = examples(&given, at(LONG_AFTER));
    let said: Vec<_> = found
        .iter()
        .map(|row| (row.item_id, row.said.applied, row.said.used))
        .collect();
    assert_eq!(
        said,
        [
            (-1, Some(true), None),
            (1, Some(true), Some(true)),
            (-2, Some(false), None),
        ],
        "in order of time, and a supply and an item can have the same number"
    );
    let stayed = &found[0];
    assert!(!stayed.reached_the_session() && !stayed.was_chosen() && !stayed.was_drawn());
}

#[test]
fn a_lesson_that_stayed_back_adds_nothing_to_the_record_of_any_lesson() {
    let mut given = evidence(&[(supply(1, LESSON, 1, 50), receipt(1, "used", 51))]);
    given.kept_back = vec![kept_back(1, LESSON, 2, (10, true))];
    assert_eq!(record_of(&given, 1), Some(record(0, 0, 0)));
    let live = records_at(&given, at(LONG_AFTER));
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].record, record(1, 1, 1));
}

#[test]
fn a_lesson_that_stayed_back_is_no_case_without_its_numbers_its_time_or_a_clean_history() {
    let mut given = evidence(&[]);
    let without_numbers = kept_back(1, LESSON, 1, (10, true));
    given.kept_back = vec![
        super::super::evidence::KeptBack {
            recorded: None,
            ..without_numbers
        },
        kept_back(2, LESSON, 2, (200, true)),
        kept_back(3, 99, 3, (10, true)),
    ];
    given.left_out = vec![LeftOutCase {
        lesson_id: 99,
        since: at(5),
    }];
    assert!(examples(&given, at(100)).is_empty());
}

#[test]
fn a_drawn_lesson_stands_for_the_held_ones_only_while_they_are_not_read() {
    let mut old = supply(1, LESSON, 1, 0);
    old.chance = 0.05;
    let mut live = supply(2, LESSON, 2, 10);
    (live.chance, live.kept_back_are_read) = (0.05, true);
    let found = examples(
        &evidence(&[(old, receipt(1, "used", 1)), (live, receipt(2, "used", 11))]),
        at(LONG_AFTER),
    );
    let weights: Vec<_> = found
        .iter()
        .map(|row| (row.weight().round(), row.weight_of_use().round()))
        .collect();
    assert_eq!(weights, [(20.0, 20.0), (1.0, 20.0)]);
}

#[test]
fn a_lesson_an_old_decision_kept_back_only_trains_and_adds_nothing_to_any_record() {
    let mut old = supply(-3, LESSON, 2, 10);
    (old.stayed_back, old.kept_back_are_read) = (true, true);
    let mut of_it = receipt(-3, "not_applicable", 11);
    of_it.verdict = None;
    let given = evidence(&[
        (old, of_it),
        (supply(1, LESSON, 1, 50), receipt(1, "used", 51)),
    ]);

    let found = examples(&given, at(LONG_AFTER));
    let past = &found[0];
    assert_eq!(
        (past.item_id, past.said.applied, past.said.used),
        (-3, Some(false), None)
    );
    assert!(past.only_trains && past.rebuilt && !past.reached_the_session());
    assert!(!found[1].only_trains && found[1].reached_the_session());
    assert_eq!(record_of(&given, 1), Some(record(0, 0, 0)));
    assert_eq!(
        records_at(&given, at(LONG_AFTER))[0].record,
        record(1, 1, 1)
    );
}
