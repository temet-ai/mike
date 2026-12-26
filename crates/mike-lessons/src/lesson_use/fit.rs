use super::examples::Example;
use crate::lesson_cache::selection_model::{INPUTS, Priors, Rates};

const PULL_TO_ZERO: f64 = 4.0;
const MAX_STEPS: usize = 50;
const MAX_HALVINGS: i32 = 20;
const SETTLED: f64 = 1e-8;
const SURE: f64 = 1e-9;
const STILL: f64 = 1e-9;
const PRIOR_ROWS: f64 = 10.0;
const OF_EACH_ANSWER: usize = 20;

type Vector = [f64; INPUTS];
type Matrix = [Vector; INPUTS];
type Row = (Vector, bool);

#[derive(Debug, Clone, PartialEq)]
pub struct Heads {
    pub applicable: Vec<f64>,
    pub used: Option<Vec<f64>>,
    pub priors: Priors,
}

pub fn heads(train: &[Example]) -> Heads {
    let priors = priors(train);
    let row = |example: &Example, answer: bool| (example.inputs.values(&priors), answer);
    let applicable: Vec<Row> = train
        .iter()
        .filter_map(|example| Some(row(example, example.said.applied?)))
        .collect();
    let used: Vec<Row> = train
        .iter()
        .filter_map(|example| Some(row(example, example.said.used?)))
        .collect();
    Heads {
        applicable: logistic(&applicable).to_vec(),
        used: has_both_answers(&used).then(|| logistic(&used).to_vec()),
        priors,
    }
}

fn has_both_answers(rows: &[Row]) -> bool {
    let used = rows.iter().filter(|(_, used)| *used).count();
    used.min(rows.len() - used) >= OF_EACH_ANSWER
}

fn priors(train: &[Example]) -> Priors {
    let all = rates(train.iter(), Rates::EVEN);
    let of = |program| {
        let role = train.iter().filter(|row| row.inputs.program == program);
        rates(role, all)
    };
    Priors {
        person: of(false),
        program: of(true),
    }
}

fn rates<'a>(rows: impl Iterator<Item = &'a Example>, towards: Rates) -> Rates {
    let (mut judged, mut applied, mut told, mut used) = (0.0, 0.0, 0.0, 0.0);
    for row in rows {
        judged += f64::from(u8::from(row.said.applied.is_some()));
        applied += f64::from(u8::from(row.said.applied == Some(true)));
        told += f64::from(u8::from(row.said.used.is_some()));
        used += f64::from(u8::from(row.said.used == Some(true)));
    }
    let share =
        |hits: f64, of: f64, towards: f64| (hits + PRIOR_ROWS * towards) / (of + PRIOR_ROWS);
    Rates {
        applicable: share(applied, judged, towards.applicable),
        used: share(used, told, towards.used),
    }
}

struct Scale {
    mean: Vector,
    spread: Vector,
}

impl Scale {
    fn of(rows: &[Row]) -> Self {
        let count = rows.len().max(1) as f64;
        let mut scale = Self {
            mean: [0.0; INPUTS],
            spread: [0.0; INPUTS],
        };
        for (values, _) in rows {
            add(&mut scale.mean, values, |value| value / count);
        }
        for (values, _) in rows {
            for ((spread, value), mean) in scale.spread.iter_mut().zip(values).zip(scale.mean) {
                *spread += (value - mean).powi(2) / count;
            }
        }
        for spread in &mut scale.spread {
            *spread = spread.sqrt();
        }
        scale
    }

    fn apply(&self, values: &Vector) -> Vector {
        let mut scaled = *values;
        for (at, value) in scaled.iter_mut().enumerate().skip(1) {
            *value = if self.spread[at] > STILL {
                (*value - self.mean[at]) / self.spread[at]
            } else {
                0.0
            };
        }
        scaled
    }

    fn undo(&self, scaled: &Vector) -> Vector {
        let mut weights = *scaled;
        for at in 1..INPUTS {
            weights[at] = if self.spread[at] > STILL {
                scaled[at] / self.spread[at]
            } else {
                0.0
            };
            weights[0] -= weights[at] * self.mean[at];
        }
        weights
    }
}

fn add(to: &mut Vector, values: &Vector, of: impl Fn(f64) -> f64) {
    for (total, value) in to.iter_mut().zip(values) {
        *total += of(*value);
    }
}

pub fn logistic(rows: &[(Vector, bool)]) -> Vector {
    let scale = Scale::of(rows);
    let scaled: Vec<Row> = rows
        .iter()
        .map(|(values, answer)| (scale.apply(values), *answer))
        .collect();
    let mut weights = [0.0; INPUTS];
    let mut cost = cost_of(&weights, &scaled);
    for _ in 0..MAX_STEPS {
        let (slope, curve) = slope_and_curve(&weights, &scaled);
        let Some(step) = solve(curve, slope) else {
            break;
        };
        let Some((next, lower)) = descend(&weights, &step, &scaled, cost) else {
            break;
        };
        let gained = cost - lower;
        weights = next;
        cost = lower;
        if gained < SETTLED {
            break;
        }
    }
    scale.undo(&weights)
}

pub(super) fn chance(weights: &[f64], values: &Vector) -> f64 {
    let sum: f64 = weights.iter().zip(values).map(|(w, v)| w * v).sum();
    1.0 / (1.0 + (-sum).exp())
}

fn cost_of(weights: &Vector, rows: &[Row]) -> f64 {
    let pull: f64 = weights.iter().skip(1).map(|weight| weight * weight).sum();
    let losses: f64 = rows
        .iter()
        .map(|(values, answer)| loss(chance(weights, values), *answer))
        .sum();
    losses + 0.5 * PULL_TO_ZERO * pull
}

pub fn loss(chance: f64, answer: bool) -> f64 {
    let chance = chance.clamp(SURE, 1.0 - SURE);
    if answer {
        -chance.ln()
    } else {
        -(1.0 - chance).ln()
    }
}

fn descend(from: &Vector, step: &Vector, rows: &[Row], now: f64) -> Option<(Vector, f64)> {
    (0..MAX_HALVINGS).find_map(|halvings| {
        let part = 0.5_f64.powi(halvings);
        let mut next = *from;
        add(&mut next, step, |step| -part * step);
        let found = cost_of(&next, rows);
        (found.is_finite() && found <= now).then_some((next, found))
    })
}

fn slope_and_curve(weights: &Vector, rows: &[Row]) -> (Vector, Matrix) {
    let mut slope = [0.0; INPUTS];
    let mut curve = [[0.0; INPUTS]; INPUTS];
    for at in 0..INPUTS {
        let pull = if at == 0 { STILL } else { PULL_TO_ZERO };
        slope[at] = pull * weights[at];
        curve[at][at] = pull;
    }
    for (values, answer) in rows {
        let chance = chance(weights, values);
        let error = chance - f64::from(u8::from(*answer));
        let spread = chance * (1.0 - chance);
        for (at, value) in values.iter().enumerate() {
            if *value == 0.0 {
                continue;
            }
            slope[at] += error * value;
            let scaled = spread * value;
            for (cell, other) in curve[at].iter_mut().zip(values).skip(at) {
                *cell += scaled * other;
            }
        }
    }
    for at in 1..INPUTS {
        for before in 0..at {
            curve[at][before] = curve[before][at];
        }
    }
    (slope, curve)
}

fn solve(mut matrix: Matrix, mut right: Vector) -> Option<Vector> {
    for pivot in 0..INPUTS {
        let row = matrix[pivot];
        let lead = row[pivot];
        if !lead.is_finite() || lead.abs() < f64::EPSILON * f64::EPSILON {
            return None;
        }
        for below in pivot + 1..INPUTS {
            let share = matrix[below][pivot] / lead;
            add(&mut matrix[below], &row, |above| -share * above);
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
