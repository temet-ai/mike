use super::super::cuts_tests_support::{Verdict, example};
use super::*;
use crate::lesson_cache::selection_model::{Cuts, INPUTS, Keep, KeepBar, Priors, WARM_FROM};
use crate::lesson_cache::{SelectionInputs, UseRecord};

const BAR: KeepBar = KeepBar {
    helped: 0.0,
    applied: 0.6,
    beside_text: 0.4,
    reader_sends_applied: 0.7,
    reader_sends_beside: 0.2,
};

fn model(cut: Cut) -> SelectionModel {
    let cuts = Cuts {
        warm: cut,
        cold: cut,
    };
    let mut model = SelectionModel::share_of_each_lesson(None, Priors::EVEN);
    assert_eq!(model.applicable.len(), INPUTS);
    model.cuts = cuts;
    model
}

fn keep(from: f64) -> Cut {
    Cut {
        hold_below: None,
        keep: Some(Keep { from, bar: BAR }),
    }
}

fn hold(below: f64) -> Cut {
    Cut {
        hold_below: Some(below),
        keep: None,
    }
}

fn rows(count: i64, days: i64, verdict: Verdict, applied_before: i64) -> Vec<Example> {
    (0..count)
        .map(|n| {
            let mut row = example(days * 10_000 + n + 1_000 * verdict as i64, verdict, 1.0);
            row.supplied_at += chrono::Duration::days(days);
            row.inputs = SelectionInputs {
                record: UseRecord {
                    judged: WARM_FROM,
                    applicable: applied_before,
                    told: 0,
                    used: 0,
                },
                ..SelectionInputs::default()
            };
            row
        })
        .collect()
}

fn running(cut: Cut, learnt_from: &[Example]) -> Standing {
    Standing {
        fit: ActiveSelection {
            fit_id: 4,
            learnt_until: super::super::test_data::at(24),
            model: model(cut),
        },
        learnt_from: learnt_from.iter().map(Learnt::of).collect(),
    }
}

#[test]
fn a_fit_that_only_keeps_is_faulted_by_what_it_keeps() {
    let learnt = rows(30, 0, Verdict::Applied, WARM_FROM);
    let standing = running(keep(0.6), &learnt);
    let fault_with = |newest: Vec<Example>| {
        let all = [learnt.clone(), newest.clone()].concat();
        StandingCheck::of(&standing, &all, &newest).fault()
    };
    let as_promised = [
        rows(24, 5, Verdict::Applied, WARM_FROM),
        rows(16, 5, Verdict::NotApplicable, WARM_FROM),
    ];
    assert_eq!(fault_with(as_promised.concat()), None);
    let beside = fault_with(rows(40, 5, Verdict::NotApplicable, WARM_FROM));
    assert!(beside.is_some_and(|why| why.contains("applies less often")));
    let not_kept = fault_with(rows(40, 5, Verdict::NotApplicable, 0));
    assert_eq!(not_kept, None, "the reader was asked about these");
}

#[test]
fn sessions_that_the_fit_learnt_from_say_nothing_about_it() {
    let learnt = rows(30, 0, Verdict::Applied, WARM_FROM);
    let mut newest = rows(30, 5, Verdict::NotApplicable, WARM_FROM);
    for (row, taught) in newest.iter_mut().zip(&learnt) {
        row.family_id = taught.family_id;
    }
    let all = [learnt.clone(), newest.clone()].concat();
    let check = StandingCheck::of(&running(keep(0.6), &learnt), &all, &newest);
    assert_eq!((check.fresh_families, check.fault()), (0, None));
}

#[test]
fn a_case_stands_until_it_is_gone_moves_to_another_family_or_says_something_else() {
    let learnt = rows(3, 0, Verdict::Applied, WARM_FROM);
    let standing = [running(hold(0.1), &learnt)];
    let changed = |change: fn(&mut Example)| {
        let mut now = learnt.clone();
        change(&mut now[1]);
        withdrawn(&standing, &now).len()
    };
    assert_eq!(changed(|_| ()), 0);
    assert_eq!(changed(|row| row.revision += 1), 0, "it says the same");
    assert_eq!(changed(|row| row.said.used = Some(true)), 0, "it says more");
    assert_eq!(changed(|row| row.said.applied = Some(false)), 1);
    assert_eq!(changed(|row| row.said.applied = None), 1);
    assert_eq!(changed(|row| row.family_id = 77), 1);
    assert_eq!(changed(|row| row.item_id = 77), 1);
    assert_eq!(withdrawn(&standing, &[]).len(), 1);
    let not_on_record = [running(hold(0.1), &[])];
    assert_eq!(withdrawn(&not_on_record, &learnt).len(), 1);
}

#[test]
fn a_new_fit_is_measured_on_what_it_keeps_as_well_as_on_what_it_holds() {
    let mut held_back = rows(20, 0, Verdict::Applied, WARM_FROM);
    for row in &mut held_back {
        row.chance = 0.05;
    }
    let sent = rows(40, 0, Verdict::NotApplicable, 0);
    let all = [held_back, sent].concat();
    let asks = running(Cut::default(), &all).fit;
    let by = |cut| {
        worth_more_by(&model(cut), &asks, &all).map_or((0.0, false), |by| (by.value, by.low > 0.0))
    };
    let weights = 20.0 * 20.0 + 40.0;
    let near = |found: (f64, bool), wanted: f64| {
        assert!((found.0 - wanted).abs() < 1e-9 && found.1, "{found:?}");
    };
    near(by(keep(0.6)), 10.0 * 20.0 * 20.0 / weights);
    near(by(hold(0.4)), 40.0 / weights);
    assert_eq!(by(Cut::default()), (0.0, false));
}

#[test]
fn giving_up_a_running_keep_costs_what_the_reader_would_not_have_sent() {
    let kept = rows(40, 5, Verdict::Applied, WARM_FROM);
    let keeps = running(keep(0.6), &kept).fit;
    let by = worth_more_by(&model(Cut::default()), &keeps, &kept).map(|by| by.value);
    assert!(
        by.is_some_and(|by| (by + 10.0 * 0.3).abs() < 1e-9),
        "{by:?}"
    );
    let before_it_ran = rows(40, 0, Verdict::Applied, WARM_FROM);
    let by = worth_more_by(&model(Cut::default()), &keeps, &before_it_ran).map(|by| by.value);
    assert_eq!(by, Some(0.0), "the reader did send these");
}

fn only_training(mut rows: Vec<Example>) -> Vec<Example> {
    for row in &mut rows {
        row.only_trains = true;
        row.item_id = -row.item_id;
    }
    rows
}

#[test]
fn a_row_that_only_trains_never_speaks_for_or_against_a_running_fit() {
    let learnt = rows(30, 0, Verdict::Applied, WARM_FROM);
    let standing = running(keep(0.6), &learnt);
    let newest = rows(30, 5, Verdict::Applied, WARM_FROM);
    let harmful = only_training(rows(60, 6, Verdict::NotApplicable, WARM_FROM));
    let mut of_the_newest = only_training(rows(30, 0, Verdict::NotApplicable, WARM_FROM));
    for (row, fresh) in of_the_newest.iter_mut().zip(&newest) {
        row.family_id = fresh.family_id;
    }
    let measured = [learnt.clone(), newest].concat();
    let with_readings = [measured.clone(), harmful, of_the_newest].concat();

    let before = StandingCheck::of(&standing, &measured, &measured);
    let after = StandingCheck::of(&standing, &with_readings, &with_readings);
    assert_eq!((before.fresh_families, before.fault()), (30, None));
    assert_eq!(after, before);
}

#[test]
fn a_family_that_a_fit_trained_on_through_a_reading_says_nothing_about_it() {
    let learnt = rows(30, 0, Verdict::Applied, WARM_FROM);
    let mut newest = rows(30, 5, Verdict::Applied, WARM_FROM);
    let mut read = only_training(rows(1, 1, Verdict::Applied, WARM_FROM));
    read[0].family_id = newest[0].family_id;
    newest[0].supplied_at += chrono::Duration::hours(1);
    let standing = running(keep(0.6), &[learnt.clone(), read.clone()].concat());
    let all = [learnt, read, newest.clone()].concat();
    assert_eq!(
        StandingCheck::of(&standing, &all, &newest).fresh_families,
        29
    );
}

#[test]
fn a_reading_takes_a_fit_back_only_when_the_fit_trained_on_it() {
    let measured = rows(30, 0, Verdict::Applied, WARM_FROM);
    let read = only_training(rows(2, 1, Verdict::Applied, WARM_FROM));
    let all = [measured.clone(), read.clone()].concat();
    let train = [measured.clone(), read[..1].to_vec()].concat();
    let mut standing = running(hold(0.1), &[]);
    standing.learnt_from = Learnt::what(&all, &train);
    assert_eq!(standing.learnt_from.len(), 31);

    let fits = std::slice::from_ref(&standing);
    let without = |gone: i64| -> Vec<Example> {
        let kept = all.iter().filter(|row| row.item_id != gone);
        kept.cloned().collect()
    };
    assert_eq!(withdrawn(fits, &without(read[1].item_id)).len(), 0);
    assert_eq!(withdrawn(fits, &without(read[0].item_id)).len(), 1);
}
