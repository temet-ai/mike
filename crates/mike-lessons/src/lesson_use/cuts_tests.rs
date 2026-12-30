use super::super::examples::examples;
use super::super::test_data::{at, evidence, receipt, supply};
use super::*;
use crate::lesson_cache::SelectionCall;

fn told_apart_by_the_names(sessions: i64) -> Vec<Example> {
    let rows: Vec<_> = (0..sessions)
        .map(|n| {
            let applies = n % 3 == 0;
            let mut given = supply(n + 1, n % 50, n, n);
            if !applies {
                given.prompt = Some("write the weekly letter".to_owned());
            }
            let verdict = if applies { "used" } else { "not_applicable" };
            (given, receipt(n + 1, verdict, n + 1))
        })
        .collect();
    examples(&evidence(&rows), at(100_000))
}

fn right(model: &SelectionModel, rows: &[Example]) -> (usize, usize) {
    let calls = rows
        .iter()
        .map(|row| (model.judge(&row.inputs).1, row.applied()));
    let sure: Vec<_> = calls
        .filter(|(call, _)| *call != SelectionCall::Ask)
        .collect();
    let right = sure
        .iter()
        .filter(|(call, applied)| (*call == SelectionCall::Keep) == *applied);
    (right.count(), sure.len())
}

#[test]
fn a_model_of_forty_sessions_that_tell_apart_is_sure_and_right_on_others() {
    let model = learn(&told_apart_by_the_names(40));
    assert_eq!(model.kind, ModelKind::AllInputs);
    assert!(model.cuts.cold.hold_below.is_some() && model.cuts.cold.keep_from.is_some());
    let (right, sure) = right(&model, &told_apart_by_the_names(300));
    assert!(sure >= 270, "sure of {sure} of 300");
    assert!(right * 100 >= sure * 95, "right on {right} of {sure}");
}

#[test]
fn a_model_is_sure_of_nothing_it_would_hold_where_nothing_tells_the_cases_apart() {
    let mut rows = told_apart_by_the_names(300);
    let inputs = rows[0].inputs;
    for row in &mut rows {
        row.inputs = inputs;
    }
    let cuts = learn(&rows).cuts;
    assert_eq!((cuts.cold.hold_below, cuts.cold.keep_from), (None, None));
}

fn seen<'a>(rows: &'a [Example], worth: impl Fn(usize, bool) -> f64) -> Vec<Seen<'a>> {
    rows.iter()
        .enumerate()
        .map(|(n, row)| {
            let worth = worth(n, row.applied());
            Seen {
                row,
                applied: row.applied(),
                worth,
                applicable: worth,
                decided: true,
            }
        })
        .collect()
}

#[test]
fn an_applying_lesson_is_not_given_up_to_spare_fewer_than_ten_others() {
    let rows = told_apart_by_the_names(600);
    let cut_with = |between: usize| {
        let mut spared = 0;
        let mut worth = |n: usize, applied: bool| {
            if applied {
                return if n == 0 { 0.04 } else { 0.9 };
            }
            spared += 1;
            match spared {
                1..=8 => 0.02,
                n if n <= 8 + between => 0.06,
                _ => 0.95,
            }
        };
        let each: Vec<f64> = rows
            .iter()
            .enumerate()
            .map(|(n, row)| worth(n, row.applied()))
            .collect();
        cheapest_hold(&seen(&rows, |n, _| each[n])).unwrap_or_default()
    };
    assert!((cut_with(9) - 0.03).abs() < 1e-9, "between 0.02 and 0.04");
    assert!((cut_with(30) - WORTH_LESS_THAN_IT_COSTS).abs() < 1e-9);
}

#[test]
fn a_lesson_is_kept_from_where_as_many_apply_as_of_those_sent_today() {
    let rows = told_apart_by_the_names(300);
    let apart = seen(
        &rows,
        |n, applied| if applied || n < 30 { 0.8 } else { 0.1 },
    );
    assert_eq!(lowest_keep(&apart), Some(0.8), "100 of 120 apply there");
    let level = seen(&rows, |_, _| 0.8);
    assert_eq!(lowest_keep(&level), None, "a third apply, fewer than half");
    let unlikely = seen(&rows, |_, applied| if applied { 0.4 } else { 0.1 });
    assert_eq!(lowest_keep(&unlikely), None, "none is more likely than not");
}

#[test]
fn a_lesson_the_model_does_not_decide_about_moves_no_cut() {
    let rows = told_apart_by_the_names(300);
    let mut undecided = seen(&rows, |_, applied| if applied { 0.8 } else { 0.01 });
    for one in &mut undecided {
        one.decided = false;
    }
    assert!(!cut(&undecided).decides());
}
