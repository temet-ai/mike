use super::super::test_data::dice;
use super::*;
use crate::lesson_cache::selection_model::FEATURES;

const PRESSED: usize = 1;
const UNRELATED: usize = 2;
const ALWAYS_SET: usize = 3;

fn rows(chance_of: impl Fn(f64) -> f64) -> Vec<Row> {
    (0..4_000)
        .map(|n| {
            let draw = |salt: u64| dice(n, salt);
            let mut values = [0.0; INPUTS];
            values[0] = 1.0;
            values[PRESSED] = 4.0 + 0.1 * draw(1);
            values[UNRELATED] = 100.0 * draw(2);
            values[ALWAYS_SET] = 1.0;
            let answer = draw(3) < chance_of((values[PRESSED] - 4.0) * 10.0);
            (values, answer)
        })
        .collect()
}

#[test]
fn logistic_finds_the_chance_behind_answers_on_inputs_of_any_scale() {
    let rows = rows(|pressed| 0.1 + 0.8 * pressed);
    let weights = logistic(&rows);
    assert!(weights.iter().all(|weight| weight.is_finite()));
    let mut low = rows[0].0;
    let mut high = low;
    (low[PRESSED], high[PRESSED]) = (4.01, 4.09);
    let (low, high) = (chance(&weights, &low), chance(&weights, &high));
    assert!((low - 0.18).abs() < 0.08, "{low}");
    assert!((high - 0.82).abs() < 0.08, "{high}");
    assert!((weights[UNRELATED] * 100.0).abs() < 0.4);
}

#[test]
fn an_input_that_never_changes_gets_no_weight() {
    let weights = logistic(&rows(|_| 0.3));
    assert!(weights[ALWAYS_SET].abs() < 1e-12);
    assert_eq!(FEATURES.len(), weights.len());
}

#[test]
fn logistic_on_one_kind_of_answer_or_none_stays_finite() {
    for rows in [rows(|_| 2.0), rows(|_| -1.0), Vec::new()] {
        assert!(logistic(&rows).iter().all(|weight| weight.is_finite()));
    }
}
