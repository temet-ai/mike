use chrono::{DateTime, Duration, Utc};

use super::history::JudgedSupply;
use super::{Refit, refit};
use crate::lesson_cache::{UseCalibration, UseWeights};

const SUPPLIES: i64 = 1000;

fn draw(at: i64) -> f64 {
    ((at * 7919 + 13) % 1009) as f64 / 1009.0
}

fn judged(used_when: impl Fn(i64, f64) -> f64) -> Vec<JudgedSupply> {
    (0..SUPPLIES)
        .map(|at| {
            let score = 0.05 + 0.9 * ((at * 31) % 97) as f64 / 97.0;
            let used = draw(at) < used_when(at, score);
            JudgedSupply {
                lesson_id: at,
                session_id: at,
                supplied_at: DateTime::<Utc>::UNIX_EPOCH + Duration::hours(at),
                chosen: true,
                score: Some(score),
                situation_score: None,
                fan: Some(3),
                by_words: Some(false),
                verdict: if used { "used" } else { "not_applicable" }.to_owned(),
                by_jev: at % 4 != 0,
            }
        })
        .collect()
}

fn stronger_is_likelier(_: i64, score: f64) -> f64 {
    0.05 + 0.6 * score
}

fn found(judged: &[JudgedSupply], in_force: &UseCalibration) -> Refit {
    let Some(found) = refit(judged, in_force) else {
        panic!("nothing was fitted from {} supplies", judged.len());
    };
    found
}

#[test]
fn refit_when_stronger_matches_are_used_more_is_adopted_with_a_rising_probability() {
    let refit = found(&judged(stronger_is_likelier), &UseCalibration::BUILT_IN);
    assert!(refit.adopted, "{refit:?}");
    assert!(refit.weights.score > 0.0, "{refit:?}");
    assert_eq!((refit.train_rows, refit.held_out_rows), (800, 200));
    let used: Vec<usize> = refit.bands.probability.iter().map(|b| b.used).collect();
    assert_eq!(refit.bands.probability.len(), 5);
    assert!(
        used.last() >= used.first().map(|low| low * 2).as_ref(),
        "{used:?}"
    );
}

#[test]
fn first_refit_sets_a_floor_that_keeps_nearly_every_used_supply() {
    let refit = found(&judged(stronger_is_likelier), &UseCalibration::BUILT_IN);
    let at = refit.at_floor;
    assert!(at.passed_used * 100 >= at.used * 92, "{at:?}");
    assert!(at.passed_not_applicable < at.not_applicable, "{at:?}");
}

#[test]
fn later_refit_keeps_the_floor_in_force() {
    let in_force = UseCalibration {
        id: Some(4),
        weights: UseWeights::BUILT_IN,
        floor: 0.123,
    };
    let refit = found(&judged(stronger_is_likelier), &in_force);
    assert!((refit.floor - 0.123).abs() < f64::EPSILON);
}

#[test]
fn refit_with_worse_holdout_log_loss_is_not_adopted() {
    let rule = |at: i64, score: f64| {
        let usual = stronger_is_likelier(at, score);
        if at < SUPPLIES * 4 / 5 {
            0.7 - usual
        } else {
            usual
        }
    };
    let good = found(&judged(stronger_is_likelier), &UseCalibration::BUILT_IN);
    let in_force = UseCalibration {
        id: Some(1),
        weights: good.weights,
        floor: good.floor,
    };
    let refit = found(&judged(rule), &in_force);
    assert!(
        refit.held_out_log_loss > refit.in_force_log_loss,
        "{refit:?}"
    );
    assert!(!refit.adopted);
}

#[test]
fn refit_with_too_few_used_supplies_fits_nothing() {
    let rarely = |_: i64, _: f64| 0.02;
    assert_eq!(refit(&judged(rarely), &UseCalibration::BUILT_IN), None);
    assert_eq!(refit(&[], &UseCalibration::BUILT_IN), None);
}

#[test]
fn refit_reads_only_the_newest_weeks() {
    let mut history = judged(stronger_is_likelier);
    let old: Vec<JudgedSupply> = history
        .iter()
        .map(|row| JudgedSupply {
            supplied_at: row.supplied_at - Duration::days(200),
            ..row.clone()
        })
        .collect();
    let alone = found(&history, &UseCalibration::BUILT_IN);
    history.extend(old);
    let with_old = found(&history, &UseCalibration::BUILT_IN);
    assert_eq!(alone.train_rows, with_old.train_rows);
}
