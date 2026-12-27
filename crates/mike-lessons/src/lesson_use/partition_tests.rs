use chrono::Duration;

use super::super::examples::{Example, examples};
use super::super::test_data::{at, evidence, receipt, supply};
use super::*;

const NOW: i64 = 24 * 70;

struct Given {
    family: i64,
    day: i64,
    known_day: i64,
}

fn given(family: i64, day: i64, known_day: i64) -> Given {
    Given {
        family,
        day,
        known_day,
    }
}

fn busy_week(first_family: i64, day: i64, families: i64) -> Vec<Given> {
    (0..families)
        .map(|n| given(first_family + n, day, day + 1))
        .collect()
}

fn rows(given: &[Given]) -> Vec<Example> {
    let rows: Vec<_> = given
        .iter()
        .enumerate()
        .map(|(n, one)| {
            let item = i64::try_from(n).unwrap_or(0) + 1;
            (
                supply(item, 1, one.family, one.day * 24),
                receipt(item, "applied", one.known_day * 24),
            )
        })
        .collect();
    examples(&evidence(&rows), at(NOW))
}

fn enough_in_each_week() -> Vec<Given> {
    let mut all = busy_week(1_000, 65, 80);
    all.extend(busy_week(2_000, 58, 20));
    all.extend(busy_week(3_000, 40, 90));
    all
}

#[test]
fn the_newest_week_is_the_test_the_week_before_it_calibrates_and_the_rest_trains() {
    let parts = parts(&rows(&enough_in_each_week()), at(NOW));
    assert_eq!(
        [&parts.train, &parts.calibration, &parts.test].map(|part| part.len()),
        [90, 20, 80]
    );
    assert_eq!(parts.test_from, at(NOW) - Duration::days(7));
    assert_eq!(parts.calibration_from, at(NOW) - Duration::days(14));
    assert_eq!(parts.left_out, LeftOut::default());
}

#[test]
fn a_thin_week_is_joined_by_the_weeks_before_it_while_enough_is_left_to_train_on() {
    let mut thin = busy_week(1_000, 65, 40);
    thin.extend(busy_week(2_000, 58, 40));
    thin.extend(busy_week(3_000, 51, 20));
    thin.extend(busy_week(4_000, 30, 90));
    let whole = parts(&rows(&thin), at(NOW));
    assert_eq!(whole.test_from, at(NOW) - Duration::days(14));
    assert_eq!((whole.test.len(), whole.calibration.len()), (80, 20));

    let sparse: Vec<Given> = (0..10)
        .map(|week| given(week, 69 - 7 * week, 70 - 7 * week))
        .collect();
    let kept = parts(&rows(&sparse), at(NOW));
    assert!(kept.test.len() <= 6, "{}", kept.test.len());
    assert!(!kept.train.is_empty());
}

#[test]
fn a_family_in_a_later_part_leaves_the_earlier_ones() {
    let mut shared = enough_in_each_week();
    shared.push(given(1_000, 41, 42));
    shared.push(given(2_000, 41, 42));
    shared.push(given(1_001, 58, 59));
    let parts = parts(&rows(&shared), at(NOW));
    let all = [&parts.train, &parts.calibration, &parts.test].map(|part| families(part));
    assert!(all[0].is_disjoint(&all[1]) && all[0].is_disjoint(&all[2]));
    assert!(all[1].is_disjoint(&all[2]));
    assert_eq!(parts.left_out.family_in_a_later_part, 3);
}

#[test]
fn a_verdict_known_only_after_the_part_ended_is_left_out_of_it() {
    let mut late = enough_in_each_week();
    late.push(given(5_000, 41, 60));
    late.push(given(5_001, 58, 64));
    let parts = parts(&rows(&late), at(NOW));
    assert_eq!((parts.train.len(), parts.calibration.len()), (90, 20));
    assert_eq!(parts.left_out.known_too_late, 2);
}

fn only_training(given: &[Given]) -> Vec<Example> {
    let mut found = rows(given);
    for row in &mut found {
        row.only_trains = true;
    }
    found
}

#[test]
fn a_row_that_only_trains_moves_no_window_and_is_never_measured_on() {
    let measured = rows(&enough_in_each_week());
    let without = parts(&measured, at(NOW));
    let past = [
        given(8_000, 41, 42),
        given(8_001, 41, 60),
        given(2_000, 41, 42),
        given(8_002, 58, 59),
        given(8_003, 65, 66),
    ];
    let with = parts(&[measured, only_training(&past)].concat(), at(NOW));

    assert_eq!(
        (with.test_from, with.calibration_from),
        (without.test_from, without.calibration_from)
    );
    assert_eq!(
        (&with.test, &with.calibration),
        (&without.test, &without.calibration)
    );
    let added: Vec<i64> = with
        .train
        .iter()
        .filter(|row| row.only_trains)
        .map(|row| row.family_id)
        .collect();
    assert_eq!(added, [8_000]);
    assert_eq!(with.train.len(), without.train.len() + 1);
    let left_out = LeftOut {
        family_in_a_later_part: 1,
        known_too_late: 1,
        too_new_to_train: 2,
    };
    assert_eq!(with.left_out, left_out);
}
