use chrono::{DateTime, Utc};

use super::super::history::Labelled;
use super::{cost_of, fit, log_loss, slope_and_curve, solve};
use crate::lesson_cache::use_probability::INPUTS;
use crate::lesson_cache::{UseInputs, UseRecord, UseWeights};

fn row(at: u32) -> Labelled {
    let score = 0.05 + f64::from(at * 17 % 89) / 100.0;
    let fan = at % 7 + 1;
    let used = f64::from(at * 37 % 100) / 100.0 < score / f64::from(fan).sqrt();
    Labelled {
        supplied_at: DateTime::<Utc>::UNIX_EPOCH,
        inputs: UseInputs {
            score,
            record: UseRecord::default(),
            fan: Some(fan),
            situation: at.is_multiple_of(3).then_some(0.1),
            by_words: at.is_multiple_of(5),
        },
        used,
        applicable: used,
        by_jev: true,
    }
}

fn rows() -> Vec<Labelled> {
    (0..400).map(row).collect()
}

#[test]
fn fit_lowers_the_log_loss_and_ends_where_the_slope_is_flat() {
    let (prior, rows) = (UseWeights::BUILT_IN, rows());
    let fitted = fit(&prior, &rows);
    assert!(log_loss(&fitted, &rows) < log_loss(&prior, &rows));
    let (slope, _) = slope_and_curve(&fitted.to_array(), &prior.to_array(), &rows);
    assert!(slope.iter().all(|part| part.abs() < 1e-2), "{slope:?}");
}

#[test]
fn fit_without_rows_returns_the_built_in_weights() {
    let prior = UseWeights::BUILT_IN;
    assert_eq!(fit(&prior, &[]).to_array(), prior.to_array());
}

#[test]
fn slope_agrees_with_the_change_in_cost() {
    let (prior, rows) = (UseWeights::BUILT_IN.to_array(), rows());
    let at = prior.map(|weight| weight + 0.1);
    let (slope, _) = slope_and_curve(&at, &prior, &rows);
    for (input, expected) in slope.iter().enumerate() {
        let moved = |by: f64| {
            let mut near = at;
            near[input] += by;
            cost_of(&near, &prior, &rows)
        };
        let measured = (moved(1e-5) - moved(-1e-5)) / 2e-5;
        assert!(
            (measured - expected).abs() < 1e-3,
            "{input}: {measured} {expected}"
        );
    }
}

#[test]
fn solve_of_a_matrix_with_an_empty_row_has_no_answer() {
    assert_eq!(solve([[0.0; INPUTS]; INPUTS], [1.0; INPUTS]), None);
}
