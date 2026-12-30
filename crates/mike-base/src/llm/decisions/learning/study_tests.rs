use std::collections::BTreeSet;

use chrono::Duration;
use serde_json::json;

use super::case::{Case, Evidence, Inputs, cases_of};
use super::cutoffs::Cutoffs;
use super::figures::pairs;
use super::made_up_cases::{day, evidence, ranked, yes_no};
use super::model::Kind;
use super::policy::Policy;
use super::reading::Reader;
use super::split::split;
use super::study::{Decision, Setting, Study, study};

fn studied(rows: &[Evidence], policy: &Policy) -> anyhow::Result<Study> {
    let setting = Setting {
        policy,
        reader: Reader::OneAnswer,
        in_force: None,
        looks: 0,
    };
    study(&cases_of(rows, &BTreeSet::new()), &setting)
        .ok_or_else(|| anyhow::anyhow!("there is nothing to study"))
}

#[test]
fn study_model_that_beats_todays_answer_goes_in_use() -> anyhow::Result<()> {
    let found = studied(&yes_no(600, 0.6), &Policy::default())?;

    assert_eq!(found.decision, Decision::Activated, "{}", found.reason);
    let model = found.model.ok_or_else(|| anyhow::anyhow!("no model"))?;
    assert_eq!((model.kind, model.fault()), (Kind::YesNo, None));
    assert!(model.inputs.iter().all(|input| input.name != "always"));
    let told = model
        .tell(&Inputs::Plain(
            [("signal".to_owned(), 0.95), ("noise".to_owned(), 0.5)].into(),
        ))
        .ok_or_else(|| anyhow::anyhow!("no answer"))?;
    assert_eq!(told.answer, "true");
    assert!(told.confidence > 0.9);
    Ok(())
}

#[test]
fn study_choice_among_changing_options_ranks_them() -> anyhow::Result<()> {
    let found = studied(&ranked(600), &Policy::default())?;

    assert_eq!(found.decision, Decision::Activated, "{}", found.reason);
    let model = found.model.ok_or_else(|| anyhow::anyhow!("no model"))?;
    assert_eq!(model.kind, Kind::Ranked);
    let offered =
        json!({"opt/new/overlap": 0.9, "opt/new/age": 0.1, "opt/x/overlap": 0.1, "opt/x/age": 0.5});
    let inputs = Inputs::of(&offered).ok_or_else(|| anyhow::anyhow!("not readable"))?;
    assert_eq!(
        model.tell(&inputs).map(|told| told.answer),
        Some("new".to_owned())
    );
    Ok(())
}

#[test]
fn study_model_clearly_worse_than_today_stays_out() -> anyhow::Result<()> {
    let mut rows = yes_no(600, 1.0);
    for row in rows.iter_mut().rev().take(60) {
        row.target = (row.target != "true").to_string();
        row.incumbent = Some(row.target.clone());
    }

    let found = studied(&rows, &Policy::default())?;

    let compared = &found.metrics["compared"];
    assert!(
        compared["gain_high"].as_f64() < Some(0.0),
        "{}",
        found.metrics
    );
    assert_eq!(found.decision, Decision::Kept, "{}", found.reason);
    assert!(
        found.reason.starts_with("it is worse than today's answers"),
        "{}",
        found.reason
    );
    Ok(())
}

#[test]
fn study_without_todays_answers_goes_in_use_uncompared() -> anyhow::Result<()> {
    let mut rows = yes_no(600, 0.6);
    for row in &mut rows {
        row.incumbent = None;
    }

    let found = studied(&rows, &Policy::default())?;

    assert_eq!(found.decision, Decision::Activated, "{}", found.reason);
    assert_eq!(found.metrics["compared"]["pairs"], 0);
    assert!(found.reason.starts_with("no case has"), "{}", found.reason);
    assert!(found.model.is_some());
    Ok(())
}

#[test]
fn study_every_known_outcome_counts_also_from_a_part_of_the_point() -> anyhow::Result<()> {
    let mut rows = yes_no(600, 0.6);
    for row in &mut rows {
        row.whole_point = false;
    }

    let found = studied(&rows, &Policy::default())?;

    assert_eq!(found.decision, Decision::Activated, "{}", found.reason);
    assert_eq!(
        found.metrics["compared"]["pairs"],
        found.test_ids.len(),
        "{}",
        found.metrics
    );
    Ok(())
}

#[test]
fn study_of_a_few_cases_fits_and_takes_its_calibration_from_the_newest() -> anyhow::Result<()> {
    let mut rows = yes_no(40, 0.6);
    for (at, row) in rows.iter_mut().enumerate() {
        let days_before = if at < 30 { 40 } else { 0 };
        row.decided_at -= Duration::days(days_before);
        row.known_at -= Duration::days(days_before);
    }

    let found = studied(&rows, &Policy::default())?;

    assert!(found.model.is_some(), "{}", found.reason);
    assert!(found.calibration_ids.len() >= 5, "{}", found.counts);
    let trained: BTreeSet<_> = found.train_ids.iter().collect();
    assert!(found.calibration_ids.iter().all(|id| !trained.contains(id)));
    Ok(())
}

#[test]
fn study_a_new_fit_that_loses_to_the_one_in_use_does_not_replace_it() -> anyhow::Result<()> {
    let rows = yes_no(600, 0.6);
    let policy = Policy::default();
    let mut in_use = studied(&rows, &policy)?
        .model
        .ok_or_else(|| anyhow::anyhow!("no model"))?;
    in_use.decides_from = 0.0;
    let mut noise = rows.clone();
    for row in &mut noise {
        let hidden = row.features["noise"].clone();
        if row.decided_at < day(30) {
            row.features["signal"] = hidden;
        }
    }
    let setting = Setting {
        policy: &policy,
        reader: Reader::OneAnswer,
        in_force: Some(&in_use),
        looks: 0,
    };
    let found = study(&cases_of(&noise, &BTreeSet::new()), &setting)
        .ok_or_else(|| anyhow::anyhow!("there is nothing to study"))?;

    assert!(found.metrics["compared"]["gain"].as_f64() < Some(0.0));
    assert_eq!(found.decision, Decision::Kept, "{}", found.reason);
    Ok(())
}

fn never(critical: &[&str], never_wrongly: &[&str]) -> Policy {
    let owned = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect();
    Policy {
        critical: owned(critical),
        never_wrongly: owned(never_wrongly),
        ..Policy::default()
    }
}

#[test]
fn study_answers_that_may_never_be_wrong_may_not_become_more_than_today() -> anyhow::Result<()> {
    let policy = never(&[], &["true"]);
    let mut careful = yes_no(600, 0.6);
    for row in &mut careful {
        row.incumbent = Some("false".to_owned());
    }
    let found = studied(&careful, &policy)?;
    assert_eq!(found.decision, Decision::Kept);
    assert!(
        found.reason.contains("may never be wrong"),
        "{}",
        found.reason
    );

    let found = studied(&yes_no(600, 0.6), &policy)?;
    assert_eq!(found.decision, Decision::Activated, "{}", found.reason);
    Ok(())
}

#[test]
fn study_leaves_what_the_caller_would_not_act_on_to_todays_answer() -> anyhow::Result<()> {
    let with = |cutoffs| Policy {
        cutoffs: Some(sqlx::types::Json(cutoffs)),
        ..Policy::default()
    };
    let rows = yes_no(600, 0.6);
    let coverage = |found: &Study| found.metrics["model"]["coverage"].as_f64();

    let open = studied(&rows, &with(Cutoffs::none_needed()))?;
    let strict = studied(&rows, &with(Cutoffs::of(&[("true", 0.9), ("false", 0.9)])))?;
    let unreachable = studied(&rows, &with(Cutoffs::of(&[("*", 0.999_999_999)])))?;

    assert!(coverage(&strict) < coverage(&open));
    assert_eq!(coverage(&unreachable), Some(0.0));
    let compared = &unreachable.metrics["compared"];
    assert_eq!(
        (&compared["wins"], &compared["losses"]),
        (&json!(0), &json!(0))
    );
    Ok(())
}

#[test]
fn pairs_an_unsure_model_leaves_the_case_to_todays_answer() -> anyhow::Result<()> {
    let rows = yes_no(400, 0.6);
    let cases = cases_of(&rows, &BTreeSet::new());
    let some: Vec<&Case> = cases.usable.iter().collect();
    let sure = studied(&rows, &Policy::default())?
        .model
        .ok_or_else(|| anyhow::anyhow!("no model"))?;
    let mut never_sure = sure.clone();
    never_sure.decides_from = 2.0;
    let mut always_sure = sure;
    always_sure.decides_from = 0.0;

    let found = pairs(&some, Reader::OneAnswer, &never_sure, Some(&always_sure));

    assert!(found.iter().all(|pair| pair.before.is_some()));
    let usual: Vec<_> = some.iter().map(|case| case.incumbent.clone()).collect();
    let after: Vec<_> = found.into_iter().map(|pair| pair.after).collect();
    assert_eq!(after, usual);
    Ok(())
}

#[test]
fn study_with_one_answer_only_names_what_is_missing() -> anyhow::Result<()> {
    let mut rows = yes_no(600, 0.6);
    rows.retain(|row| row.target == "false");

    let found = studied(&rows, &Policy::default())?;

    assert_eq!(
        (found.decision, found.model),
        (Decision::Insufficient, None)
    );
    assert!(
        found.reason.contains("two different answers (now false:"),
        "{}",
        found.reason
    );
    Ok(())
}

#[test]
fn study_twice_from_the_same_evidence_gives_the_same_model_and_figures() -> anyhow::Result<()> {
    let rows = yes_no(400, 0.6);
    let mut shuffled = rows.clone();
    shuffled.reverse();

    let (one, other) = (
        studied(&rows, &Policy::default())?,
        studied(&shuffled, &Policy::default())?,
    );

    assert_eq!(one.manifest_digest, other.manifest_digest);
    assert_eq!(one.model, other.model);
    assert_eq!(one.metrics["compared"], other.metrics["compared"]);
    Ok(())
}

#[test]
fn study_changed_target_input_or_group_changes_the_manifest() -> anyhow::Result<()> {
    let rows = yes_no(400, 0.6);
    let mut corrected = rows.clone();
    corrected[10].target = if rows[10].target == "true" {
        "false"
    } else {
        "true"
    }
    .to_owned();

    let digest =
        |rows: &[Evidence]| studied(rows, &Policy::default()).map(|found| found.manifest_digest);
    assert_ne!(digest(&rows)?, digest(&corrected)?);
    let mut other_input = rows.clone();
    other_input[10].features["noise"] = json!(0.123);
    assert_ne!(digest(&rows)?, digest(&other_input)?);
    let mut other_group = rows.clone();
    other_group[10].group_key = rows[11].group_key.clone();
    assert_ne!(digest(&rows)?, digest(&other_group)?);
    Ok(())
}

fn parts<'a>(split: &'a super::split::Split<'_>) -> [&'a [&'a Case]; 4] {
    [
        &split.train,
        &split.calibration,
        &split.test,
        &split.reserved,
    ]
}

#[test]
fn split_keeps_a_group_in_one_part_and_late_labels_out() -> anyhow::Result<()> {
    let mut rows = yes_no(600, 0.6);
    for row in &mut rows {
        row.group_key = format!("session:{}", row.id % 97);
        if row.id % 13 == 0 {
            row.known_at = row.decided_at + Duration::days(40);
        }
    }
    for (id, row) in rows.iter_mut().enumerate().take(200) {
        row.group_key = format!("early:{id}");
    }
    rows[599].group_key = "early:3".to_owned();
    let cases = cases_of(&rows, &BTreeSet::new());

    let split =
        split(&cases.usable, &Policy::default()).ok_or_else(|| anyhow::anyhow!("no split"))?;

    let groups: Vec<BTreeSet<usize>> = parts(&split)
        .iter()
        .map(|part| super::case::groups_in(part))
        .collect();
    for (at, one) in groups.iter().enumerate() {
        assert!(
            groups
                .iter()
                .skip(at + 1)
                .all(|other| one.is_disjoint(other))
        );
    }
    assert!(!split.train.is_empty() && !split.test.is_empty());
    assert!(
        split
            .train
            .iter()
            .all(|case| case.known_at <= split.windows.calibration_from)
    );
    assert!(
        split
            .calibration
            .iter()
            .all(|case| case.known_at <= split.windows.test_from)
    );
    assert!(split.train.iter().all(|case| case.id != 3));
    assert!(split.left_out.label_known_too_late > 0);
    Ok(())
}

#[test]
fn cases_reserved_by_group_family_or_source_never_train() -> anyhow::Result<()> {
    let mut rows = yes_no(600, 0.6);
    rows[1].family = Some("session:reserved".to_owned());
    rows[2].role = "test_only".to_owned();
    rows[3].group_key = rows[2].group_key.clone();
    rows[4].group_key = "session:named".to_owned();
    let held_back = ["session:reserved", "session:named"]
        .map(str::to_owned)
        .into();
    let cases = cases_of(&rows, &held_back);

    let split =
        split(&cases.usable, &Policy::default()).ok_or_else(|| anyhow::anyhow!("no split"))?;

    let reserved: BTreeSet<i64> = split.reserved.iter().map(|case| case.id).collect();
    assert_eq!(reserved, [1, 2, 3, 4].into());
    assert!(split.train.iter().all(|case| !reserved.contains(&case.id)));
    Ok(())
}

#[test]
fn cases_with_sources_that_disagree_are_left_out_unless_the_operator_spoke() {
    let same_item = |id: i64, writer: &str, target: &str| {
        let mut row = evidence(id, day(1), json!({"n": 1}), target);
        row.item_key = "turn:1".to_owned();
        row.writer = writer.to_owned();
        row
    };
    let none = BTreeSet::new();

    let open = cases_of(
        &[same_item(1, "git", "true"), same_item(2, "code", "false")],
        &none,
    );
    assert_eq!((open.usable.len(), open.conflicting), (0, 1));

    let settled = cases_of(
        &[
            same_item(1, "git", "true"),
            same_item(2, "operator", "false"),
        ],
        &none,
    );
    assert_eq!(settled.usable.len(), 1);
    assert_eq!(settled.usable[0].target, "false");
}

#[test]
fn an_early_curve_uses_only_observed_outcomes_and_cannot_release_weights() -> anyhow::Result<()> {
    let mut rows = yes_no(48, 0.6);
    for row in &mut rows {
        row.whole_point = false;
    }
    let last = rows.last_mut().ok_or_else(|| anyhow::anyhow!("no cases"))?;
    last.whole_point = true;
    last.source = "blind_check".into();
    let policy = Policy {
        min_class_examples: 20,
        ..Policy::default()
    };
    let found = studied(&rows, &policy)?;
    assert_eq!(
        (found.decision, found.model),
        (Decision::Insufficient, None)
    );
    let all = &found.metrics["learning_curve"][2];
    assert_eq!(all["percent"], 100);
    assert_eq!(all["test_whole_cases"], 0);
    let ordinary = rows.iter().filter(|row| !row.whole_point);
    let train_yes = ordinary
        .clone()
        .filter(|row| found.train_ids.contains(&row.id) && row.target == "true")
        .count();
    let always = (2 * train_yes >= found.train_ids.len()).to_string();
    let correct = ordinary
        .filter(|row| found.test_ids.contains(&row.id) && row.target == always)
        .count();
    assert_eq!(all["test_right_if_always_the_same"], correct);
    assert_eq!(all["test_cases"], found.test_ids.len() - 1);
    assert_eq!(all["test_groups"], all["test_cases"]);
    assert!(all["test_log_loss"].as_f64().is_some_and(f64::is_finite));
    for row in &mut rows {
        if row.whole_point {
            row.target = "withheld".into();
        }
    }
    let other = studied(&rows, &policy)?;
    assert_eq!(
        other.metrics["learning_curve"],
        found.metrics["learning_curve"]
    );
    Ok(())
}

#[test]
fn study_a_model_decides_only_where_it_is_sure() -> anyhow::Result<()> {
    let rows = yes_no(600, 0.1);
    let usual = studied(&rows, &Policy::default())?;
    let asked = studied(
        &rows,
        &Policy {
            min_confidence: Some(0.6),
            ..Policy::default()
        },
    )?;
    let from = |found: &Study| found.metrics["decides_from"].as_f64();
    assert!(from(&usual) >= Some(0.8), "{:?}", from(&usual));
    assert!(from(&asked) < Some(0.8), "{:?}", from(&asked));
    Ok(())
}
