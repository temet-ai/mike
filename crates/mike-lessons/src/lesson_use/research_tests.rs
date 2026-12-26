use super::super::examples::examples;
use super::super::test_data::{at, dice, evidence, receipt, supply};
use super::*;

fn cases_where(applies: impl Fn(i64) -> bool, lessons: i64, families: i64) -> Vec<Example> {
    let rows: Vec<_> = (0..families)
        .map(|n| {
            let mut given = supply(n + 1, n % lessons + 1, n + 1, n * 5);
            let applied = applies(n);
            given.prompt_match = Some(if applied { 0.6 } else { 0.2 } + 0.1 * dice(n, 3));
            let said = if applied { "used" } else { "not_applicable" };
            (given, receipt(n + 1, said, n * 5 + 1))
        })
        .collect();
    examples(&evidence(&rows), at(families * 5 + 100))
}

fn gains(scores: &[Score]) -> Vec<f64> {
    scores
        .iter()
        .map(|score| score.gain_over_the_share.value)
        .collect()
}

#[test]
fn a_match_that_tells_cases_apart_gains_also_on_lessons_not_learnt_from() {
    let found = study(&cases_where(|n| dice(n, 7) < 0.5, 6, 60));
    assert_eq!((found.cases.cases, found.cases.families), (60, 60));
    assert_eq!(found.cases.lessons_that_showed_both, 6);
    for scores in [
        &found.other_sessions_same_lessons,
        &found.lessons_not_learnt_from,
        &found.forward_in_time,
    ] {
        let match_with_the_prompt = &scores[2];
        assert!(match_with_the_prompt.gain_over_the_share.low > 0.0);
        assert!(
            match_with_the_prompt
                .ranks_right
                .is_some_and(|right| right.low > 0.9)
        );
    }
    let losses: Vec<f64> = found
        .curve
        .iter()
        .map(|point| point.losses[2].median)
        .collect();
    assert_eq!(losses.len(), 5);
    assert!(
        losses[4] < losses[0],
        "more families, less loss: {losses:?}"
    );
}

#[test]
fn a_lesson_that_always_applies_looks_learnt_until_its_cases_are_left_out() {
    let mut rows = cases_where(|n| n % 4 < 2, 4, 60);
    for row in &mut rows {
        row.inputs.prompt_match = None;
    }
    let found = study(&rows);
    assert_eq!(found.cases.lessons_that_showed_both, 0);
    assert!(gains(&found.other_sessions_same_lessons)[1] > 0.3);
    assert!(gains(&found.lessons_not_learnt_from)[1].abs() < 1e-9);
}

#[test]
fn too_few_cases_of_either_answer_give_no_figures() {
    let found = study(&cases_where(|n| n == 0, 3, 30));
    assert_eq!(found.cases.applied, 1);
    assert!(found.other_sessions_same_lessons.is_empty());
    assert!(found.curve.is_empty());
}
