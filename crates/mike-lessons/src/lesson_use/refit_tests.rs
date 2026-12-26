use super::evidence::{Evidence, Said};
use super::examples::{Example, examples, manifest};
use super::test_data::{at, dice, evidence, receipt, supply};
use super::*;
use crate::lesson_cache::selection_model::{ActiveSelection, Cut, FEATURES, ModelKind, Priors};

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
fn a_fit_that_tells_used_lessons_from_the_rest_is_put_in_force_with_its_hold_cut() {
    let rows = examples(&history(named_is_used), known_at());
    let refit = found(&rows, &[]);
    assert_eq!(refit.decision, Decision::Proven, "{}", refit.reason);
    assert!(refit.model.cuts.cold.hold_below.is_some());
    assert_eq!(refit.model.cuts.cold.keep, None, "nothing was drawn");
    assert_eq!(refit.report.challenger.kind, ModelKind::AllInputs);
    assert!(!refit.report.challenger.loses_to_the_share());
    let fitted = refit.report.methods.first().and_then(|method| method.auc);
    assert!(fitted.is_some_and(|auc| auc.low > 0.7), "{fitted:?}");
    assert_eq!(refit.report.test.families, refit.report.test.rows);
    let chosen_on = refit.report.cold.chosen_on;
    assert!(chosen_on.families >= chosen_on.wanted, "{chosen_on:?}");
    let shown = serde_json::to_value(&refit.report).unwrap_or_default();
    for path in [
        "/of_each_wanted",
        "/families_wanted",
        "/cold/chosen_on/families",
        "/cold/hold/applied_families_wanted",
        "/cold/keep/drawn_families",
        "/cold/keep/drawn_families_wanted",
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
fn the_same_evidence_gives_the_same_fit_that_does_not_replace_itself_and_a_new_verdict_another_hash()
 {
    let history = history(named_is_used);
    let rows = examples(&history, known_at());
    let first = found(&rows, &[]);
    let second = found(&rows, &[standing(3, &first.model, &rows)]);
    assert_eq!(
        (&first.manifest, &first.model),
        (&second.manifest, &second.model)
    );
    assert_eq!(second.decision, Decision::KeptWhatRuns);
    assert!(second.reason.contains("fit 3"), "{}", second.reason);
    assert!(second.retired.is_empty());
    let mut corrected = history;
    corrected.receipts[3].applicable = Some(true);
    corrected.receipts[3].verdict = Some("ignored".to_owned());
    let rows = examples(&corrected, known_at());
    assert_ne!(manifest(&rows), first.manifest);
}

#[test]
fn a_fit_that_learnt_what_no_longer_holds_keeps_what_runs_and_is_still_reported() {
    let refit = found(&examples(&history(turned), known_at()), &[]);
    assert_eq!(refit.decision, Decision::KeptWhatRuns);
    assert!(!refit.model.cuts.decides());
    assert!(refit.reason.contains("nothing proven"), "{}", refit.reason);
    assert!(
        refit
            .report
            .methods
            .iter()
            .any(|method| method.auc.is_some())
    );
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
        keep: None,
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
fn a_running_fit_that_now_holds_back_lessons_that_apply_is_taken_back() {
    let rows = examples(&history(turned), known_at());
    let refit = found(&rows, &[standing(3, &told_by_the_names(0.3), &rows)]);
    assert_eq!(refit.decision, Decision::TookBack, "{}", refit.reason);
    assert_eq!(refit.retired.len(), 1);
    assert!(refit.retired[0].why.contains("holds back"), "{refit:?}");
}

#[test]
fn every_standing_fit_that_harms_goes_out_with_the_newest_so_that_none_can_come_back() {
    let good = told_by_the_names(0.3);
    let rows = examples(&history(turned), known_at());
    let decides_nothing = SelectionModel {
        cuts: Cuts::default(),
        ..good.clone()
    };
    let fits = [
        standing(9, &good, &rows),
        standing(5, &decides_nothing, &rows),
        standing(3, &good, &rows),
    ];
    let refit = found(&rows, &fits);
    let gone: Vec<i64> = refit.retired.iter().map(|one| one.fit_id).collect();
    assert_eq!(gone, [9, 3]);
    assert_eq!(refit.report.worth_more.map(|worth| worth.than_fit), Some(5));
}

#[test]
fn a_better_fit_that_replaces_a_harmful_one_takes_it_out_as_well() {
    let rows = examples(&history(named_is_used), known_at());
    let harmful = told_by_the_names(1.0);
    let refit = found(&rows, &[standing(3, &harmful, &rows)]);
    assert_eq!(refit.decision, Decision::Proven, "{}", refit.reason);
    assert_eq!(refit.retired.len(), 1);
    assert_eq!(refit.learnt_from.len(), rows.len());
}

#[test]
fn a_fit_goes_out_when_a_case_it_learnt_from_is_withdrawn_also_when_too_little_is_left() {
    let rows = examples(&history(named_is_used), known_at());
    let running = standing(3, &told_by_the_names(0.3), &rows);
    let without_the_first = &rows[1..];
    let refit = found(without_the_first, std::slice::from_ref(&running));
    assert_eq!(refit.decision, Decision::Proven, "{}", refit.reason);
    assert!(refit.retired[0].why.starts_with("1 of the"), "{refit:?}");

    for left in [&rows[..40], &rows[..0]] {
        let Outcome::TooLittle(why) = refit_with(left, &running) else {
            panic!("fitted on {} cases", left.len());
        };
        assert_eq!(why.retired().len(), 1);
    }
}

fn refit_with(rows: &[Example], running: &Standing) -> Outcome {
    super::refit(rows, std::slice::from_ref(running), known_at())
}

#[test]
fn families_that_only_show_use_do_not_count_towards_the_families_a_fit_needs() {
    let mut rows = examples(&history(named_is_used), known_at());
    for (n, row) in rows.iter_mut().enumerate() {
        row.family_id = if n % 2 == 0 {
            n as i64 / 60
        } else {
            10_000 + n as i64
        };
        if n % 2 != 0 {
            row.said = Said {
                applied: None,
                used: Some(true),
            };
        }
    }
    let Outcome::TooLittle(why) = refit(&rows, &[], known_at()) else {
        panic!("fitted on 30 families");
    };
    assert!(
        why.train.applied.min(why.train.beside) >= why.of_each_wanted,
        "{why:?}"
    );
    assert!(why.train.families > why.families_wanted);
    assert!(why.train.families_where_known < why.families_wanted);
}

#[test]
fn too_little_evidence_fits_nothing_and_says_what_is_missing() {
    let rarely = examples(&history(|_, _| 0.01), known_at());
    let Outcome::TooLittle(why) = refit(&rarely, &[], known_at()) else {
        panic!("fitted on almost no use");
    };
    assert!(why.train.applied < why.of_each_wanted);
    assert!(rarely.iter().any(|row| row.said.applied == Some(false)));
    assert!(matches!(refit(&[], &[], known_at()), Outcome::TooLittle(_)));
}

#[test]
fn the_share_of_each_lesson_is_chosen_where_the_prompts_tell_nothing_apart() {
    let mut same_prompt = history(named_is_used);
    for (n, supply) in same_prompt.supplies.iter_mut().enumerate() {
        supply.lesson_id = n as i64 % 40;
        supply.prompt = Some("write the weekly letter".to_owned());
    }
    let refit = found(&examples(&same_prompt, known_at()), &[]);
    assert_eq!(refit.model.kind, ModelKind::ShareOfEachLesson);
    assert_eq!(refit.decision, Decision::Proven, "{}", refit.reason);
    assert!(refit.model.cuts.warm.hold_below.is_some());
}

#[test]
fn a_fit_that_does_not_beat_the_share_on_the_newest_weeks_is_not_put_in_force() {
    let model = told_by_the_names(0.3);
    let unproven = choose_and_prove(&model, (&[], &[]), true);
    let gains = EqualText {
        prompts: 90,
        cases: 90,
        use_not_known: 0,
        used_families: 80,
        used_families_wanted: 30,
        uses_as_sent: Some(1.0),
        uses_with_this: Some(2.0),
        gained: Some(Interval {
            value: 1.0,
            low: 0.5,
            high: 1.5,
        }),
        estimate_with_parts_of_lessons: None,
    };
    let decided_with = |low: Option<f64>| {
        let challenger = Challenger {
            kind: ModelKind::AllInputs,
            gain_over_the_share_where_chosen: None,
            gain_over_the_share_on_the_test: low.map(|low| Interval {
                value: 0.2,
                low,
                high: 0.3,
            }),
        };
        let candidate = Candidate {
            model: &model,
            challenger: &challenger,
            slices: (&unproven, &unproven),
            equal_text: &gains,
        };
        decide(&candidate, &[], None)
    };
    for not_sure in [None, Some(-0.01), Some(0.0)] {
        let (decision, reason) = decided_with(not_sure);
        assert_eq!(decision, Decision::KeptWhatRuns);
        assert!(reason.contains("share of each lesson"), "{reason}");
    }
    assert_eq!(decided_with(Some(0.01)).0, Decision::Proven);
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
    assert!(refit.report.test.applied >= 75, "{:?}", refit.report.test);
}
