use serde_json::to_value;

use super::super::examples::examples;
use super::super::test_data::{at, evidence, receipt, supply};
use super::*;

fn rows(sessions: std::ops::Range<i64>) -> Vec<Example> {
    let given: Vec<_> = sessions
        .map(|n| {
            let applies = n % 3 == 0;
            let mut given = supply(n + 1, n % 7, n, n * 10);
            if !applies {
                given.prompt = Some("write the weekly letter".to_owned());
            }
            let verdict = if applies { "used" } else { "not_applicable" };
            (given, receipt(n + 1, verdict, n * 10 + 1))
        })
        .collect();
    examples(&evidence(&given), at(100_000))
}

fn split(train: i64) -> Parts {
    Parts {
        train: rows(0..train),
        calibration: rows(1_000..1_120),
        test: rows(2_000..2_060),
        ..Parts::default()
    }
}

fn made_from(split: &Parts) -> SelectionModel {
    choose(heads(&split.train), (&split.calibration, &split.test)).model
}

fn learnt_from(steps: &[Step]) -> Vec<(usize, usize, usize)> {
    let counted = |step: &Step| (step.percent, step.groups, step.cases);
    steps.iter().map(counted).collect()
}

#[test]
fn the_best_fixed_answer_is_the_more_common_one_among_the_tested_cases() {
    let mut split = split(200);
    for row in &mut split.test {
        row.said.applied = row.said.applied.map(|applied| !applied);
    }
    for step in curve_of(&split, &made_from(&split)) {
        let fixed = step.tested.map(|tested| {
            (
                tested.test_right_if_always_the_same,
                tested.test_right_by_the_best_fixed_answer,
            )
        });
        assert_eq!(fixed, Some((20, 40)), "usual before is not usual now");
    }
}

#[test]
fn every_step_learns_from_older_sessions_and_is_tested_on_the_same_newer_cases() {
    let split = split(200);
    let steps = curve_of(&split, &made_from(&split));
    let wanted = [(25, 50, 50), (50, 100, 100), (100, 200, 200)];
    assert_eq!(learnt_from(&steps), wanted);
    for step in &steps {
        let Some(tested) = step.tested else {
            panic!("not measured: {step:?}");
        };
        let counted = (
            tested.test_cases,
            tested.test_groups,
            tested.test_whole_cases,
        );
        assert_eq!(counted, (60, 60, 60));
        assert_eq!(tested.test_right_if_always_the_same, 40);
        assert_eq!(tested.test_right_by_the_best_fixed_answer, 40);
        assert!(tested.test_right <= tested.test_cases);
    }
    let last = steps.last().and_then(|step| step.tested);
    assert!(last.is_some_and(|last| last.test_right > last.test_right_if_always_the_same));
}

#[test]
fn a_run_without_a_model_tries_with_everything_known_before_the_test() {
    let steps = trial(&split(40));
    let wanted = [(25, 40, 40), (50, 80, 80), (100, 160, 160)];
    assert_eq!(learnt_from(&steps), wanted);
    let tested: Vec<_> = steps
        .iter()
        .filter_map(|step| Some(step.tested?.test_cases))
        .collect();
    assert_eq!(tested, [60, 60, 60]);
}

#[test]
fn a_step_that_cannot_be_measured_says_why_and_shows_no_result() {
    let few = Parts {
        calibration: Vec::new(),
        ..split(24)
    };
    let shown = to_value(trial(&few)).unwrap_or_default();
    let first = serde_json::json!({
        "measured": false, "percent": 25, "groups": 6, "cases": 6, "why": TOO_FEW,
    });
    assert_eq!(shown[0], first);
    assert_eq!(shown[2]["measured"], true);
    assert!(shown[2].get("why").is_none());

    let untested = Parts {
        test: Vec::new(),
        ..split(200)
    };
    let steps = trial(&untested);
    assert_eq!(steps.len(), 3);
    assert!(
        steps
            .iter()
            .all(|step| !step.measured && step.why == Some(NOTHING_NEWER))
    );
    assert!(trial(&Parts::default()).is_empty());
}

#[test]
fn a_session_enters_when_the_last_of_its_results_was_known() {
    let mut train = rows(0..4);
    train[0].available_at = at(500);
    let mut again = train[1].clone();
    again.available_at = at(400);
    train.push(again);
    assert_eq!(oldest_known_first(&settled(&train)), [2, 3, 1, 0]);
}

#[test]
fn the_last_step_is_the_model_that_the_run_made() {
    let split = split(200);
    let made = made_from(&split);
    let other = SelectionModel::share_of_each_lesson(None, made.priors);
    let (with_made, with_other) = (curve_of(&split, &made), curve_of(&split, &other));
    assert_eq!(with_made[..2], with_other[..2]);
    assert_ne!(with_made[2], with_other[2]);
}
