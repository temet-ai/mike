use super::super::cuts_tests_support::{Row, Verdict, example, many, scored};
use super::*;

const TODAY: KeepBar = KeepBar {
    helped: 0.5,
    applied: 0.5,
    beside_text: 0.5,
    reader_sends_applied: 1.0,
    reader_sends_beside: 1.0,
};

fn one_in(each: i64, n: i64) -> Verdict {
    if n % each == 0 {
        Verdict::Used
    } else {
        Verdict::NotApplicable
    }
}

fn with_drawn(count: i64, applies_one_in: i64) -> Vec<Row> {
    let mut rows = many(300, Verdict::NotApplicable, 1.0, |_| 0.2);
    rows.extend(many(100, Verdict::Used, 1.0, |_| 0.8));
    rows.extend((0..count).map(|n| Row {
        example: example(90_000 + n, one_in(applies_one_in, n), 0.05),
        applicable: 0.9,
    }));
    rows
}

fn proof(rows: &[Row]) -> Proof {
    check_keep(&scored(rows), Some(0.7)).proof
}

#[test]
fn keeping_is_proven_on_enough_drawn_lessons_that_surely_apply_as_often_as_todays() {
    assert_eq!(proof(&with_drawn(60, 2)), Proof::Proven);
    assert_eq!(proof(&with_drawn(60, 10)), Proof::NoBetterThanToday);
    assert_eq!(
        proof(&with_drawn(60, 4)),
        Proof::NoBetterThanToday,
        "as often as today, and not surely so"
    );
    assert_eq!(proof(&with_drawn(20, 1)), Proof::TooFewDrawnFamilies);
    assert_eq!(proof(&with_drawn(0, 1)), Proof::TooFewDrawnFamilies);
    let nothing_to_keep = check_keep(&scored(&with_drawn(60, 2)), None);
    assert_eq!(nothing_to_keep.proof, Proof::NoCut);
    assert_eq!(nothing_to_keep.proven(), None);
}

#[test]
fn too_few_families_of_todays_prove_nothing_about_a_keep() {
    let mut rows = many(29, Verdict::NotApplicable, 1.0, |_| 0.2);
    rows.extend((0..60).map(|n| Row {
        example: example(90_000 + n, Verdict::Used, 0.05),
        applicable: 0.9,
    }));
    let check = check_keep(&scored(&rows), Some(0.7));
    assert_eq!(check.proof, Proof::TooFewFamiliesToday);
    assert_eq!((check.drawn_families, check.sent_families), (60, 29));
}

#[test]
fn a_drawn_lesson_counts_for_as_many_as_it_stands_for() {
    let mut rows = with_drawn(60, 2);
    for row in rows.iter_mut().filter(|row| row.applicable > 0.85) {
        let applied = row.example.said.applied == Some(true);
        row.example.chance = if applied { 0.5 } else { 0.05 };
    }
    let check = check_keep(&scored(&rows), Some(0.7));
    let kept = check.applied.map(|applied| applied.kept);
    assert!(
        kept.is_some_and(|kept| (kept - 2.0 / 22.0).abs() < 1e-9),
        "{kept:?}"
    );
    assert_eq!(check.proof, Proof::NoBetterThanToday);
}

#[test]
fn families_that_hold_both_sides_are_drawn_together() {
    let mut rows = Vec::new();
    for family in 0..60 {
        let good = family % 2 == 0;
        let side = |n: i64, chance, applies| {
            let mut row = Row {
                example: example(
                    n,
                    if applies {
                        Verdict::Used
                    } else {
                        Verdict::NotApplicable
                    },
                    chance,
                ),
                applicable: 0.9,
            };
            row.example.family_id = family;
            row
        };
        rows.push(side(family, 1.0, good));
        rows.push(side(1_000 + family, 0.05, good));
    }
    let rows = scored(&rows);
    let rows: Vec<&Scored<'_>> = rows.iter().collect();
    let found = compared(&rows, 0.7, THAT_APPLIED);
    let difference = found.map(|found| found.difference);
    let by_wilson = Interval {
        value: 0.0,
        low: 0.0,
        high: 0.0,
    }
    .no_narrower_than_between((0.5, 60), (0.5, 60));
    assert_eq!(
        difference,
        Some(by_wilson),
        "the same families move both sides alike"
    );
}

#[test]
fn a_keep_that_puts_long_texts_beside_the_work_costs_more_than_today() {
    let mut rows = with_drawn(60, 2);
    for row in rows.iter_mut().filter(|row| row.applicable > 0.85) {
        let applied = row.example.said.applied == Some(true);
        row.example.inputs.chars = if applied { 10 } else { 2_000 };
    }
    let check = check_keep(&scored(&rows), Some(0.7));
    assert!(
        check
            .applied
            .is_some_and(|applied| applied.difference.low > 0.0)
    );
    assert_eq!(check.proof, Proof::CostsMoreThanToday);
    assert_eq!(check.proven(), None);
}

#[test]
fn a_proven_keep_carries_what_the_reader_did_as_its_bar() {
    let mut rows = with_drawn(60, 2);
    rows.extend(
        many(30, Verdict::Used, 1.0, |_| 0.95)
            .into_iter()
            .map(|mut row| {
                row.example.family_id += 500_000;
                row
            }),
    );
    let keep = check_keep(&scored(&rows), Some(0.7)).proven();
    let bar = keep.map(|keep| keep.bar).unwrap_or_default();
    assert!((bar.applied - 130.0 / 430.0).abs() < 1e-9);
    assert!((bar.beside_text - 300.0 / 430.0).abs() < 1e-9);
    let sent = 130.0 / (130.0 + 30.0 * 20.0);
    assert!((bar.reader_sends_applied - sent).abs() < 1e-9);
    assert!(bar.reader_sends_beside.abs() < 1e-9);
}

fn kept_check(applied: i64, beside: i64, long: u32) -> KeptCheck {
    let mut rows = many(applied, Verdict::Used, 1.0, |_| 0.9);
    rows.extend(many(beside, Verdict::NotApplicable, 1.0, |_| 0.9));
    rows.extend(many(200, Verdict::Applied, 1.0, |_| 0.3));
    for row in &mut rows {
        let beside = row.example.said.applied == Some(false);
        row.example.inputs.chars = if beside { long } else { 100 };
    }
    let keep = Keep {
        from: 0.7,
        bar: TODAY,
    };
    check_kept(&scored(&rows), Some(keep))
}

#[test]
fn a_running_keep_is_held_to_its_bar_for_what_applies_and_for_its_text_apart() {
    let harm = |check: KeptCheck| (check.applies_less, check.costs_more);
    assert_eq!(harm(kept_check(60, 40, 100)), (false, false));
    assert_eq!(
        harm(kept_check(20, 80, 10)),
        (true, false),
        "short, and beside the work"
    );
    assert_eq!(
        harm(kept_check(60, 40, 2_000)),
        (false, true),
        "long where it is beside"
    );
    assert_eq!(harm(kept_check(20, 80, 100)), (true, true));
    assert_eq!(
        harm(kept_check(0, 9, 100)),
        (false, false),
        "nine families say too little"
    );
    let without = check_kept(
        &scored(&many(50, Verdict::NotApplicable, 1.0, |_| 0.9)),
        None,
    );
    assert_eq!((without.families, harm(without)), (0, (false, false)));
}

#[test]
fn a_keep_is_not_proven_while_use_is_unknown_or_lower_than_todays() {
    let of = |kept: Verdict, today: Verdict| {
        let mut rows = many(300, Verdict::NotApplicable, 1.0, |_| 0.2);
        rows.extend(many(100, today, 1.0, |_| 0.8));
        rows.extend((0..60).map(|n| Row {
            example: example(90_000 + n, kept, 0.05),
            applicable: 0.9,
        }));
        check_keep(&scored(&rows), Some(0.7))
    };
    let proven = of(Verdict::Used, Verdict::Used);
    assert_eq!(proven.proof, Proof::Proven);
    assert_eq!(proven.drawn_families_of_known_use, 60);
    let unknown = of(Verdict::Applied, Verdict::Used);
    assert_eq!(unknown.proof, Proof::TooFewFamiliesOfKnownUse);
    assert_eq!(unknown.proven(), None);
    let ignored = of(Verdict::Ignored, Verdict::Used);
    assert_eq!(ignored.proof, Proof::HelpsLessThanToday);
    let nobody_uses_any = of(Verdict::Ignored, Verdict::Ignored);
    assert_eq!(
        nobody_uses_any.proof,
        Proof::HelpsLessThanToday,
        "zero is no gain over zero"
    );
}
