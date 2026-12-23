use super::history::Labelled;
use crate::lesson_cache::UseWeights;
use crate::lesson_cache::use_probability::INPUTS;

const PULL_TO_BUILT_IN: f64 = 1.0;
const MAX_STEPS: usize = 50;
const MAX_HALVINGS: i32 = 20;
const SETTLED: f64 = 1e-8;
const SURE: f64 = 1e-9;

type Vector = [f64; INPUTS];
type Matrix = [Vector; INPUTS];

pub fn log_loss(weights: &UseWeights, rows: &[Labelled]) -> f64 {
    let sum: f64 = rows.iter().map(|row| loss_of(weights, row)).sum();
    sum / rows.len().max(1) as f64
}

fn loss_of(weights: &UseWeights, row: &Labelled) -> f64 {
    let probability = weights.probability(&row.inputs).clamp(SURE, 1.0 - SURE);
    if row.used {
        -probability.ln()
    } else {
        -(1.0 - probability).ln()
    }
}

pub fn fit(prior: &UseWeights, rows: &[Labelled]) -> UseWeights {
    let start = prior.to_array();
    let mut weights = start;
    let mut cost = cost_of(&weights, &start, rows);
    for _ in 0..MAX_STEPS {
        let (slope, curve) = slope_and_curve(&weights, &start, rows);
        let Some(step) = solve(curve, slope) else {
            break;
        };
        let Some((next, lower)) = descend(&weights, &step, |at| cost_of(at, &start, rows), cost)
        else {
            break;
        };
        let gained = cost - lower;
        weights = next;
        cost = lower;
        if gained < SETTLED {
            break;
        }
    }
    UseWeights::from_array(weights)
}

fn cost_of(weights: &Vector, prior: &Vector, rows: &[Labelled]) -> f64 {
    let pull: f64 = weights
        .iter()
        .zip(prior)
        .map(|(weight, prior)| (weight - prior).powi(2))
        .sum();
    let at = UseWeights::from_array(*weights);
    rows.iter().map(|row| loss_of(&at, row)).sum::<f64>() + 0.5 * PULL_TO_BUILT_IN * pull
}

fn descend(
    from: &Vector,
    step: &Vector,
    cost: impl Fn(&Vector) -> f64,
    now: f64,
) -> Option<(Vector, f64)> {
    (0..MAX_HALVINGS).find_map(|halvings| {
        let part = 0.5_f64.powi(halvings);
        let mut next = *from;
        for (weight, step) in next.iter_mut().zip(step) {
            *weight -= part * step;
        }
        let found = cost(&next);
        (found.is_finite() && found <= now).then_some((next, found))
    })
}

fn slope_and_curve(weights: &Vector, prior: &Vector, rows: &[Labelled]) -> (Vector, Matrix) {
    let at = UseWeights::from_array(*weights);
    let mut slope = [0.0; INPUTS];
    let mut curve = [[0.0; INPUTS]; INPUTS];
    for (((slope, line), weight), (index, prior)) in slope
        .iter_mut()
        .zip(curve.iter_mut())
        .zip(weights)
        .zip(prior.iter().enumerate())
    {
        *slope = PULL_TO_BUILT_IN * (weight - prior);
        if let Some(diagonal) = line.get_mut(index) {
            *diagonal = PULL_TO_BUILT_IN;
        }
    }
    for row in rows {
        let values = row.inputs.values();
        let probability = at.probability(&row.inputs);
        let error = probability - f64::from(u8::from(row.used));
        let spread = probability * (1.0 - probability);
        for ((slope, line), value) in slope.iter_mut().zip(curve.iter_mut()).zip(values) {
            *slope += error * value;
            for (cell, other) in line.iter_mut().zip(values) {
                *cell += spread * value * other;
            }
        }
    }
    (slope, curve)
}

fn solve(mut matrix: Matrix, mut right: Vector) -> Option<Vector> {
    for pivot in 0..INPUTS {
        let row = matrix[pivot];
        let lead = row[pivot];
        if !lead.is_finite() || lead.abs() < f64::EPSILON {
            return None;
        }
        for below in pivot + 1..INPUTS {
            let share = matrix[below][pivot] / lead;
            for (cell, above) in matrix[below].iter_mut().zip(row) {
                *cell -= share * above;
            }
            right[below] -= share * right[pivot];
        }
    }
    let mut solved = [0.0; INPUTS];
    for at in (0..INPUTS).rev() {
        let known: f64 = (at + 1..INPUTS)
            .map(|other| matrix[at][other] * solved[other])
            .sum();
        solved[at] = (right[at] - known) / matrix[at][at];
    }
    Some(solved)
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
