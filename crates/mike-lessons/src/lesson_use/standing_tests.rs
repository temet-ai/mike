use super::super::examples::examples;
use super::super::test_data::{at, evidence, receipt, supply};
use super::*;
use crate::lesson_cache::selection_model::{Cut, Cuts, FEATURES, Priors};

fn rows(sessions: std::ops::Range<i64>, applies: impl Fn(i64) -> bool) -> Vec<Example> {
    let given: Vec<_> = sessions
        .map(|n| {
            let mut given = supply(n + 1, n % 50, n, n);
            if n % 2 != 0 {
                given.prompt = Some("write the weekly letter".to_owned());
            }
            let verdict = if applies(n) { "used" } else { "not_applicable" };
            (given, receipt(n + 1, verdict, n + 1))
        })
        .collect();
    examples(&evidence(&given), at(100_000))
}

fn named(n: i64) -> bool {
    n % 2 == 0
}

fn model(hold_below: Option<f64>, keep_from: Option<f64>) -> SelectionModel {
    let applicable = FEATURES
        .iter()
        .map(|name| match *name {
            "one" => -3.0,
            "names_match" => 6.0,
            _ => 0.0,
        })
        .collect();
    let cut = Cut {
        hold_below,
        keep_from,
    };
    let cuts = Cuts {
        warm: cut,
        cold: cut,
    };
    SelectionModel::new(applicable, None, Priors::EVEN, cuts)
}

fn running(model: SelectionModel, learnt_from: &[Example]) -> Standing {
    Standing {
        fit: ActiveSelection {
            fit_id: 4,
            learnt_until: at(24),
            model,
        },
        learnt_from: learnt_from.iter().map(Learnt::of).collect(),
    }
}

#[test]
fn a_fit_that_holds_lessons_that_apply_in_other_sessions_goes_out() {
    let learnt = rows(0..40, named);
    let fit = running(model(Some(0.5), None), &learnt);
    let turned = [learnt.clone(), rows(100..160, |n| !named(n))].concat();
    let harmed = InUse::of(&fit, &turned);
    assert_eq!((harmed.decided, harmed.decided_right), (30, 0));
    let out = harmed.retired().map(|gone| (gone.fit_id, gone.why));
    assert!(
        out.is_some_and(|(id, why)| id == 4 && why.contains("0 of 30 lessons in 30 sessions")),
        "{harmed:?}"
    );

    let as_before = [learnt.clone(), rows(100..160, named)].concat();
    assert_eq!(InUse::of(&fit, &as_before).retired(), None);
    let too_few = [learnt, rows(100..118, |n| !named(n))].concat();
    assert_eq!(InUse::of(&fit, &too_few).retired(), None, "9 sessions");
}

#[test]
fn a_fit_that_sends_what_hardly_ever_applies_goes_out() {
    let fit = running(model(None, Some(0.5)), &[]);
    let beside = InUse::of(&fit, &rows(0..80, |_| false));
    assert_eq!((beside.decided, beside.decided_right), (40, 0));
    assert!(beside.retired().is_some());
    let mostly = InUse::of(&fit, &rows(0..80, |n| n % 4 == 0));
    assert_eq!(mostly.retired(), None);
}

#[test]
fn what_a_fit_learnt_from_and_rows_that_only_train_say_nothing_about_it() {
    let learnt = rows(0..40, |n| !named(n));
    let mut only_train = rows(100..160, |n| !named(n));
    for row in &mut only_train {
        row.only_trains = true;
    }
    let fit = running(model(Some(0.5), None), &learnt);
    assert_eq!(InUse::of(&fit, &[learnt, only_train].concat()).decided, 0);
}

#[test]
fn a_new_fit_is_measured_against_what_was_sent_or_against_the_one_that_runs() {
    let test = rows(100..200, named);
    let new = model(Some(0.5), Some(0.5));
    let against_today = HeldOut::of(&new, None, &test);
    assert_eq!(
        (
            against_today.cases,
            against_today.right,
            against_today.right_now
        ),
        (100, 100, 50),
        "all of them were sent, and half applied"
    );
    assert_eq!(against_today.right_if_always_the_same, 50);
    assert!(!against_today.is_clearly_worse());

    let worse = model(Some(1.0), None);
    let runs = running(new, &test[..20]);
    let against_a_fit = HeldOut::of(&worse, Some(&runs), &test);
    assert_eq!(against_a_fit.than_fit, Some(4));
    assert_eq!(against_a_fit.cases, 80, "it learnt from the other 20");
    assert_eq!((against_a_fit.right, against_a_fit.right_now), (40, 80));
    assert!(against_a_fit.is_clearly_worse());
}

#[test]
fn a_few_worse_answers_do_not_make_a_new_fit_clearly_worse() {
    let holds_all = model(Some(1.0), None);
    let few = HeldOut::of(&holds_all, None, &rows(100..108, named));
    assert_eq!((few.right, few.right_now), (4, 4));
    assert!(few.gained.is_some_and(|gained| gained.value < 0.0));
    assert!(!few.is_clearly_worse(), "8 sessions");
    assert!(!HeldOut::of(&holds_all, None, &[]).is_clearly_worse());
}
