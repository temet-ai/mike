use std::collections::BTreeSet;

use super::case::{Evidence, cases_of};
use super::made_up_cases::yes_no;
use super::policy::Policy;
use super::reading::Reader;
use super::study::{Decision, Setting, Study, study};

fn studied(rows: &[Evidence]) -> anyhow::Result<Study> {
    let policy = Policy::default();
    let setting = Setting {
        policy: &policy,
        reader: Reader::OneAnswer,
        in_force: None,
        looks: 0,
    };
    study(&cases_of(rows, &BTreeSet::new()), &setting)
        .ok_or_else(|| anyhow::anyhow!("there is nothing to study"))
}

fn drawn_as_hard(rows: &[Evidence], ids: &BTreeSet<i64>, target: Option<&str>) -> Vec<Evidence> {
    let mut rows = rows.to_vec();
    for row in rows.iter_mut().filter(|row| ids.contains(&row.id)) {
        row.whole_point = false;
        if let Some(target) = target {
            row.target = target.to_owned();
        }
    }
    rows
}

fn every_second(ids: &[i64]) -> BTreeSet<i64> {
    ids.iter().copied().step_by(2).collect()
}

#[test]
fn study_hard_cases_never_move_the_chances_or_the_limit() -> anyhow::Result<()> {
    let rows = yes_no(1_200, 0.6);
    let usual = studied(&rows)?;
    let hard = every_second(&usual.calibration_ids);

    let as_they_are = studied(&drawn_as_hard(&rows, &hard, None))?;
    let all_said_yes = studied(&drawn_as_hard(&rows, &hard, Some("true")))?;

    assert!(!hard.is_empty());
    assert_eq!(as_they_are.model, all_said_yes.model);
    assert!(as_they_are.model.is_some());
    let calibration = &as_they_are.metrics["calibration"];
    assert_eq!(calibration["hard_or_partial_cases_left_out"], hard.len());
    assert_eq!(
        calibration["chosen_on_cases_that_stand_for_the_point"],
        true
    );
    assert_eq!(
        as_they_are.decision,
        Decision::Better,
        "{}",
        as_they_are.reason
    );
    Ok(())
}

#[test]
fn study_chances_measured_on_hard_cases_alone_keep_it_out_of_force() -> anyhow::Result<()> {
    let rows = yes_no(600, 0.6);
    let usual = studied(&rows)?;
    assert_eq!(usual.decision, Decision::Better, "{}", usual.reason);

    let test: BTreeSet<_> = usual.test_ids.iter().copied().collect();
    let hard = rows
        .iter()
        .filter(|row| !test.contains(&row.id))
        .map(|row| row.id)
        .collect();
    let found = studied(&drawn_as_hard(&rows, &hard, None))?;

    assert_eq!(found.decision, Decision::Kept);
    assert!(
        found
            .reason
            .contains("stand for everything the point is asked"),
        "{}",
        found.reason
    );
    let calibration = &found.metrics["calibration"];
    assert_eq!(
        calibration["chosen_on_cases_that_stand_for_the_point"],
        false
    );
    Ok(())
}

#[test]
fn study_calibration_is_shown_apart_for_hard_test_cases() -> anyhow::Result<()> {
    let rows = yes_no(1_200, 0.6);
    let usual = studied(&rows)?;
    let whole = &usual.metrics["calibration"];
    assert_eq!(whole["on_hard_or_partial_cases"]["measured"], false);
    assert_eq!(
        whole["on_cases_that_stand_for_the_point"]["cases"],
        usual.test_ids.len()
    );

    let hard = every_second(&usual.test_ids);
    let found = studied(&drawn_as_hard(&rows, &hard, None))?;
    let apart = &found.metrics["calibration"];
    assert_eq!(apart["on_hard_or_partial_cases"]["cases"], hard.len());
    assert_eq!(
        apart["on_cases_that_stand_for_the_point"]["cases"],
        usual.test_ids.len() - hard.len()
    );
    Ok(())
}
