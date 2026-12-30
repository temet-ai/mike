use super::super::test_data::{at, evidence, receipt, supply};
use super::*;
use crate::lesson_use::examples::examples;

const NOW: i64 = 24 * 70;

fn rows(given: &[(i64, i64)]) -> Vec<Example> {
    let rows: Vec<_> = given
        .iter()
        .zip(1..)
        .map(|(&(family, day), item)| {
            (
                supply(item, 1, family, day * 24),
                receipt(item, "applied", day * 24 + 1),
            )
        })
        .collect();
    examples(&evidence(&rows), at(NOW))
}

fn one_a_day(days: std::ops::Range<i64>) -> Vec<(i64, i64)> {
    days.map(|day| (day, day)).collect()
}

#[test]
fn the_newest_fifth_of_the_cases_is_the_test_and_the_rest_trains() {
    let parts = parts(&rows(&one_a_day(20..70)), at(NOW));
    assert_eq!((parts.train.len(), parts.test.len()), (40, 10));
    let newest = parts.train.iter().map(|row| row.supplied_at).max();
    let first = parts.test.iter().map(|row| row.supplied_at).min();
    assert!(newest < first);
    assert_eq!(parts.left_out, LeftOut::default());
}

#[test]
fn the_test_reaches_back_two_weeks_at_most_so_that_newer_cases_train() {
    let old = parts(&rows(&one_a_day(0..50)), at(NOW));
    assert_eq!((old.train.len(), old.test.len()), (50, 0));
    let mut busy_long_ago = one_a_day(0..70);
    busy_long_ago.extend((0..400).map(|n| (1_000 + n, 60)));
    let recent = parts(&rows(&busy_long_ago), at(NOW));
    let since = at(NOW) - Duration::days(MOST_DAYS_TO_TEST);
    assert!(recent.test.iter().all(|row| row.supplied_at >= since));
}

#[test]
fn a_session_in_the_test_teaches_nothing() {
    let mut shared = one_a_day(20..70);
    shared.extend([(69, 21), (68, 22), (30, 23)]);
    let parts = parts(&rows(&shared), at(NOW));
    assert!(families(&parts.train).is_disjoint(&families(&parts.test)));
    assert_eq!(parts.left_out.family_in_the_test, 2);
}

#[test]
fn a_row_that_only_trains_moves_no_window_is_never_tested_on_and_teaches_up_to_today() {
    let measured = rows(&one_a_day(20..70));
    let without = parts(&measured, at(NOW));
    let mut past = rows(&[(800, 41), (801, 69), (69, 41)]);
    for row in &mut past {
        row.only_trains = true;
    }
    let with = parts(&[measured, past].concat(), at(NOW));
    assert_eq!(with.test, without.test);
    let added: Vec<i64> = with
        .train
        .iter()
        .filter(|row| row.only_trains)
        .map(|row| row.family_id)
        .collect();
    assert_eq!(added, [800, 801]);
}
