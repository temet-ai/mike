use super::evidence::Evidence;
use super::examples::{Example, examples, manifest};
use super::test_data::{at, dice, evidence, receipt, supply};
use super::*;
use crate::lesson_cache::selection_model::{
    ActiveSelection, Cut, Cuts, FEATURES, ModelKind, Priors,
};

const DAYS: i64 = 45;
const A_DAY: i64 = 40;

fn history(chance_of_use: impl Fn(i64, bool) -> f64) -> Evidence {
    let rows: Vec<_> = (0..DAYS * A_DAY)
        .map(|n| {
            let named = n % 2 == 0;
            let hours = n * 24 / A_DAY;
            let mut given = supply(n + 1, n % 400, n, hours);
            if !named {
                given.prompt = Some("write the weekly letter".to_owned());
            }
            let verdict = if dice(n, 5) < chance_of_use(hours / 24, named) {
                "used"
            } else {
                "not_applicable"
            };
            (given, receipt(n + 1, verdict, hours + 1))
        })
        .collect();
    evidence(&rows)
}

fn known_at() -> DateTime<Utc> {
    at(DAYS * 24)
}

fn found(rows: &[Example], standing: &[Standing]) -> Refit {
    match refit(rows, standing, known_at()) {
        Outcome::Fitted(refit) => *refit,
        Outcome::TooLittle(why) => panic!("nothing was fitted: {why:?}"),
    }
}

fn named_is_used(_: i64, named: bool) -> f64 {
    if named { 0.6 } else { 0.0 }
}

#[test]
fn a_fit_goes_in_force_when_it_is_made_with_what_it_was_right_on() {
    let rows = examples(&history(named_is_used), known_at());
    let refit = found(&rows, &[]);
    assert_eq!(refit.decision, Decision::InForce, "{}", refit.reason);
    assert!(refit.model.cuts.cold.hold_below.is_some());
    assert_eq!(refit.model.kind, ModelKind::AllInputs);
    let held_out = &refit.report.held_out;
    assert!(held_out.right > held_out.right_now, "{held_out:?}");
    assert!(
        refit
            .reason
            .contains(&format!("{} of the {}", held_out.right, held_out.cases)),
        "{}",
        refit.reason
    );
    assert_eq!(refit.learnt_from.len(), refit.report.train.rows);
    let shown = serde_json::to_value(&refit.report).unwrap_or_default();
    for path in [
        "/of_each_wanted",
        "/train/applied",
        "/train/beside",
        "/learning_curve/0/percent",
        "/learning_curve/2/test_right",
        "/learning_curve/2/test_cases",
        "/learning_curve/2/test_groups",
    ] {
        let number = shown.pointer(path).and_then(serde_json::Value::as_i64);
        assert!(number.is_some(), "the decisions page reads {path}");
    }
}

#[test]
fn a_few_dozen_cases_are_enough_for_a_fit_in_force() {
    let rows = examples(&history(named_is_used), known_at());
    let refit = found(&rows[rows.len() - 60..], &[]);
    assert_eq!(refit.decision, Decision::InForce, "{}", refit.reason);
}

#[test]
fn the_same_evidence_gives_the_same_fit_and_a_new_verdict_another_hash() {
    let history = history(named_is_used);
    let rows = examples(&history, known_at());
    let (first, second) = (found(&rows, &[]), found(&rows, &[]));
    assert_eq!(
        (&first.manifest, &first.model),
        (&second.manifest, &second.model)
    );
    let mut corrected = history;
    corrected.receipts[3].applicable = Some(true);
    corrected.receipts[3].verdict = Some("ignored".to_owned());
    let rows = examples(&corrected, known_at());
    assert_ne!(manifest(&rows), first.manifest);
}

fn two_weeks_before() -> DateTime<Utc> {
    known_at() - chrono::Duration::days(14)
}

fn standing(fit_id: i64, model: &SelectionModel, rows: &[Example]) -> Standing {
    let learnt_until = two_weeks_before();
    Standing {
        fit: ActiveSelection {
            fit_id,
            learnt_until,
            model: model.clone(),
        },
        learnt_from: rows
            .iter()
            .filter(|row| row.supplied_at <= learnt_until)
            .map(Learnt::of)
            .collect(),
    }
}

fn told_by_the_names(hold_below: f64) -> SelectionModel {
    let applicable = FEATURES
        .iter()
        .map(|name| match *name {
            "one" => -3.0,
            "names_match" => 5.0,
            _ => 0.0,
        })
        .collect();
    let cut = Cut {
        hold_below: Some(hold_below),
        keep_from: None,
    };
    let cuts = Cuts {
        warm: cut,
        cold: cut,
    };
    SelectionModel::new(applicable, None, Priors::EVEN, cuts)
}

fn turned(day: i64, named: bool) -> f64 {
    if (day < DAYS - 14) == named { 0.6 } else { 0.0 }
}

#[test]
fn a_new_fit_takes_the_place_of_the_one_that_runs() {
    let rows = examples(&history(named_is_used), known_at());
    let refit = found(&rows, &[standing(3, &told_by_the_names(0.3), &rows)]);
    assert_eq!(refit.decision, Decision::InForce, "{}", refit.reason);
    assert_eq!(refit.report.held_out.than_fit, Some(3));
    let gone: Vec<_> = refit.retired.iter().map(|one| one.fit_id).collect();
    assert_eq!(gone, [3]);
    assert!(refit.retired[0].why.contains("newer fit"));
}

#[test]
fn a_new_fit_that_is_clearly_worse_than_the_one_that_runs_does_not_replace_it() {
    let learnt_the_old_way = examples(&history(turned), known_at());
    let mut knows_better = told_by_the_names(0.3);
    for weight in &mut knows_better.applicable {
        *weight = -*weight;
    }
    knows_better.applicable[0] = 2.0;
    let refit = found(
        &learnt_the_old_way,
        &[standing(3, &knows_better, &learnt_the_old_way)],
    );
    assert_eq!(refit.decision, Decision::KeptWhatRuns, "{}", refit.reason);
    assert!(refit.reason.contains("clearly worse"), "{}", refit.reason);
    assert!(refit.retired.is_empty());
}

#[test]
fn every_running_fit_that_harms_goes_out_also_when_no_new_one_can_be_made() {
    let rows = examples(&history(turned), known_at());
    let harmful = told_by_the_names(0.3);
    let fits = [standing(9, &harmful, &rows), standing(3, &harmful, &rows)];
    let refit = found(&rows, &fits);
    let gone: Vec<i64> = refit.retired.iter().map(|one| one.fit_id).collect();
    assert_eq!(gone, [9, 3]);
    assert_eq!(refit.report.held_out.than_fit, None);

    let newest_that_fail: Vec<Example> = rows
        .iter()
        .filter(|row| row.supplied_at > two_weeks_before() && row.applied())
        .cloned()
        .collect();
    let Outcome::TooLittle(why) = refit_with(&newest_that_fail, &fits[0]) else {
        panic!("fitted on {} cases of one kind", newest_that_fail.len());
    };
    assert_eq!(why.retired().len(), 1);
}

fn refit_with(rows: &[Example], running: &Standing) -> Outcome {
    super::refit(rows, std::slice::from_ref(running), known_at())
}

#[test]
fn too_little_evidence_fits_nothing_and_says_what_is_missing() {
    let one_kind = examples(&history(|_, _| 0.0), known_at());
    let Outcome::TooLittle(why) = refit(&one_kind, &[], known_at()) else {
        panic!("fitted on one kind of answer");
    };
    assert_eq!((why.train.applied, why.of_each_wanted), (0, LEAST_OF_EACH));
    assert!(matches!(refit(&[], &[], known_at()), Outcome::TooLittle(_)));
}

#[test]
fn a_lessons_own_record_is_enough_where_the_prompts_tell_nothing_apart() {
    let mut same_prompt = history(named_is_used);
    for (n, supply) in same_prompt.supplies.iter_mut().enumerate() {
        supply.lesson_id = n as i64 % 40;
        supply.prompt = Some("write the weekly letter".to_owned());
    }
    let refit = found(&examples(&same_prompt, known_at()), &[]);
    assert_eq!(refit.decision, Decision::InForce, "{}", refit.reason);
    assert!(refit.model.cuts.warm.hold_below.is_some());
}

#[test]
fn cases_that_nothing_tells_apart_put_no_fit_in_force() {
    let mut alike = history(|_, _| 0.33);
    for supply in &mut alike.supplies {
        supply.lesson_id = 1;
        supply.prompt = Some("write the weekly letter".to_owned());
    }
    let refit = found(&examples(&alike, known_at()), &[]);
    assert_eq!(refit.decision, Decision::KeptWhatRuns, "{}", refit.reason);
    assert!(refit.reason.contains("not sure"), "{}", refit.reason);
}
