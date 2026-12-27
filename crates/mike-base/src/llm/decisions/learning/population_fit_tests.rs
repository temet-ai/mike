use std::collections::BTreeSet;

use anyhow::{Context, Result};
use serde_json::json;

use super::{DIRECT, INDIRECT, SETTLED, Score, Support, Trial, weight};
use crate::llm::decisions::learning::case::{Cases, Evidence, grouped};
use crate::llm::decisions::learning::census::Census;
use crate::llm::decisions::learning::fit::{fit, weighted};
use crate::llm::decisions::learning::made_up_cases::{day, evidence};
use crate::llm::decisions::learning::policy::Policy;
use crate::llm::decisions::learning::population::Opportunity;
use crate::llm::decisions::learning::reading::Reader;
use crate::llm::decisions::learning::split::for_study;
use crate::llm::decisions::learning::study::{Setting, calibrated, study};

fn row(id: i64, when: i64, source: (&str, i32), reversed: bool) -> Evidence {
    let signal = id % 2 == 0;
    let target = (signal != reversed).to_string();
    let mut row = evidence(
        id,
        day(when),
        json!({"signal": if signal { 1 } else { -1 }}),
        &target,
    );
    row.whole_point = false;
    row.source = source.0.to_owned();
    row.source_version = source.1;
    row
}

fn fixture() -> Cases {
    let mut rows: Vec<_> = (0..12).map(|id| row(id, 0, DIRECT, false)).collect();
    rows.extend((12..36).map(|id| row(id, 0, SETTLED, true)));
    rows.extend((36..48).map(|id| row(id, 5, DIRECT, false)));
    let sources = [DIRECT, DIRECT, INDIRECT, SETTLED, (DIRECT.0, 2)];
    rows.extend(
        (48..)
            .zip(sources)
            .map(|(id, source)| row(id, 8, source, false)),
    );
    let mut census = Census::default();
    for row in rows.iter().filter(|row| matches!(row.id, 36 | 48)) {
        census.items.push(Opportunity {
            item_id: row.id,
            item_key: row.item_key.clone(),
            group_keys: vec![row.group_key.clone()],
            first_asked_at: row.decided_at,
            example_id: Some(row.id),
            answer: None,
            effective: None,
            status: None,
            yes_no: true,
        });
    }
    grouped(&rows, &BTreeSet::new(), census)
}

fn settings(policy: &Policy) -> Setting<'_> {
    Setting {
        policy,
        reader: Reader::OneAnswer,
        in_force: None,
        looks: 0,
    }
}

fn policy() -> Policy {
    Policy {
        min_class_examples: 4,
        min_test_groups: 6,
        min_confidence: Some(0.95),
        ..Policy::default()
    }
}

fn check_partition_scores(report: &serde_json::Value) {
    assert_eq!(report["winner"], "focused", "{report}");
    assert_eq!(report["calibration"]["asked_verified"]["cases"], 1);
    assert_eq!(report["calibration"]["verified"]["focused"]["right"], 12);
    assert_eq!(report["calibration"]["verified"]["ordinary"]["right"], 0);
    assert_eq!(report["train_verified"]["groups"], 12);
    assert_eq!(report["train_auxiliary"], 24);
    let held = &report["held_out"];
    for key in [
        "asked_verified",
        "other_verified",
        "indirect",
        "already_settled",
        "other",
    ] {
        assert_eq!(held[key]["cases"], 1, "{held}");
    }
    assert_eq!(held["asked_verified"]["focused"]["right"], 1);
}

#[test]
fn study_prefers_verified_gain_before_seeing_held_out_answers() -> Result<()> {
    let mut cases = fixture();
    let policy = policy();
    let setting = settings(&policy);
    let found = study(&cases, &setting).context("no study")?;
    let report = &found.metrics["population_fit"];
    check_partition_scores(report);
    assert_eq!(found.metrics["live_test"]["paired"], 0);
    let model = found.model.context("no winner")?;
    assert!(model.decides_from >= 0.95);
    assert_eq!(model.inputs.len(), 1);
    assert_eq!(model.inputs[0].name, "signal");

    for case in cases.usable.iter_mut().filter(|case| case.id >= 48) {
        case.target = (case.target != "true").to_string();
    }
    let changed = study(&cases, &setting).context("no second study")?;
    assert_eq!(changed.model, Some(model));
    let after = &changed.metrics["population_fit"];
    assert_eq!(after["calibration"], report["calibration"]);
    assert_eq!(after["held_out"]["asked_verified"]["focused"]["right"], 0);
    Ok(())
}

#[test]
fn weak_revised_or_related_cases_cannot_unlock_the_challenger() -> Result<()> {
    let mut cases = fixture();
    for case in cases
        .usable
        .iter_mut()
        .filter(|case| (36..48).contains(&case.id))
    {
        if case.target == "true" {
            case.group = 1_000;
        } else if case.id < 42 {
            case.source = INDIRECT.0.to_owned();
        } else {
            case.source_version = 2;
        }
    }
    let policy = policy();
    let setting = settings(&policy);
    let split = for_study(&cases, &policy).context("no split")?;
    let ordinary = calibrated(
        fit(&split.train, &split.calibration).context("no ordinary fit")?,
        &split.calibration,
        &setting,
    );
    let trial = Trial::run(&ordinary, &split, &split.calibration, &setting).context("no report")?;
    let (winner, report) = trial.finish(ordinary.clone(), &split, &setting);
    assert_eq!(winner, ordinary);
    assert_eq!(report["reason"], "insufficient_verified_support");
    assert_eq!(report["calibration_verified"]["true_groups"], 1);
    assert_eq!(report["calibration_verified"]["false_groups"], 0);
    assert!(report["focused_pull"].is_null());
    Ok(())
}

#[test]
fn live_regression_vetoes_an_overall_gain() -> Result<()> {
    let mut cases = fixture();
    let first = cases
        .usable
        .iter_mut()
        .find(|case| case.id == 36)
        .context("no matched item")?;
    first.target = "false".into();
    let result = study(&cases, &settings(&policy())).context("no study")?;
    let report = &result.metrics["population_fit"];
    assert_eq!(report["reason"], "calibration_regression", "{report}");
    assert_eq!(report["winner"], "ordinary");
    assert_eq!(
        report["calibration"]["asked_verified"]["focused"]["right"],
        0
    );
    assert_eq!(report["calibration"]["verified"]["focused"]["right"], 11);
    Ok(())
}

#[test]
fn protected_losses_and_abstentions_cannot_be_hidden_by_other_gains() {
    let ordinary = Score {
        right: 9,
        protected_right: [("false".to_owned(), 4)].into(),
        decided: 6,
        ..Score::default()
    };
    let mut challenger = Score {
        right: 10,
        protected_right: [("false".to_owned(), 3), ("true".to_owned(), 7)].into(),
        decided: 8,
        ..Score::default()
    };
    assert!(!challenger.retains(&ordinary));
    challenger.protected_right.insert("false".to_owned(), 4);
    challenger.decided = 5;
    assert!(!challenger.retains(&ordinary));
    challenger.decided = 6;
    challenger.forbidden = 1;
    assert!(!challenger.retains(&ordinary));
}

#[test]
fn empty_data_do_not_supply_support_or_weights() -> Result<()> {
    let cases = fixture();
    let split = for_study(&cases, &policy()).context("no split")?;
    let ordinary = fit(&split.train, &split.calibration).context("no ordinary fit")?;
    assert!(weighted(&ordinary.model, &[], &split.calibration, weight).is_none());
    assert!(!Support::of(&[], 0).enough());
    Ok(())
}

#[test]
fn ordinary_stays_when_focused_worsens_the_overall_comparison() -> Result<()> {
    let mut cases = fixture();
    let mut extra = cases
        .usable
        .iter()
        .find(|case| case.id == 36)
        .context("no calibration item")?
        .clone();
    extra.source = SETTLED.0.to_owned();
    for id in 100..118 {
        extra.id = id;
        extra.item_key = format!("case:{id}");
        extra.group = usize::try_from(id)? + 500;
        extra.target = "false".to_owned();
        cases.usable.push(extra.clone());
    }
    cases.usable.sort_by_key(|case| (case.decided_at, case.id));
    let result = study(&cases, &settings(&policy())).context("no study")?;
    let report = &result.metrics["population_fit"];
    assert_eq!(report["reason"], "calibration_regression", "{report}");
    assert_eq!(report["winner"], "ordinary");
    assert_eq!(report["calibration"]["verified"]["focused"]["right"], 12);
    assert_eq!(report["calibration"]["overall"]["ordinary"]["right"], 18);
    Ok(())
}
