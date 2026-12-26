use std::collections::VecDeque;

const MEMORY: usize = 8;
const MOST_STEPS: usize = 200;
const MOST_HALVINGS: usize = 30;
const ENOUGH_DOWN: f64 = 1e-4;
const SETTLED: f64 = 1e-7;

struct Step {
    moved: Vec<f64>,
    turned: Vec<f64>,
    share: f64,
}

fn dot(one: &[f64], other: &[f64]) -> f64 {
    one.iter().zip(other).map(|(a, b)| a * b).sum()
}

fn minus(one: &[f64], other: &[f64]) -> Vec<f64> {
    one.iter().zip(other).map(|(a, b)| a - b).collect()
}

fn add(to: &mut [f64], times: f64, what: &[f64]) {
    for (to, what) in to.iter_mut().zip(what) {
        *to += times * what;
    }
}

fn direction(slope: &[f64], steps: &VecDeque<Step>) -> Vec<f64> {
    let mut toward = slope.to_vec();
    let mut parts = Vec::with_capacity(steps.len());
    for step in steps.iter().rev() {
        let part = step.share * dot(&step.moved, &toward);
        add(&mut toward, -part, &step.turned);
        parts.push(part);
    }
    if let Some(last) = steps.back() {
        let scale = dot(&last.moved, &last.turned) / dot(&last.turned, &last.turned);
        toward.iter_mut().for_each(|value| *value *= scale);
    }
    for (step, part) in steps.iter().zip(parts.into_iter().rev()) {
        let back = step.share * dot(&step.turned, &toward);
        add(&mut toward, part - back, &step.moved);
    }
    toward.iter_mut().for_each(|value| *value = -*value);
    toward
}

type Found = (Vec<f64>, f64, Vec<f64>);

fn go_down(
    from: &[f64],
    cost: f64,
    slope: &[f64],
    toward: &[f64],
    at: &impl Fn(&[f64]) -> (f64, Vec<f64>),
) -> Option<Found> {
    let steepness = dot(slope, toward);
    if steepness >= 0.0 {
        return None;
    }
    let mut length = 1.0;
    for _ in 0..MOST_HALVINGS {
        let mut next = from.to_vec();
        add(&mut next, length, toward);
        let (lower, next_slope) = at(&next);
        if lower.is_finite() && lower <= cost + ENOUGH_DOWN * length * steepness {
            return Some((next, lower, next_slope));
        }
        length *= 0.5;
    }
    None
}

pub fn lowest(start: Vec<f64>, at: impl Fn(&[f64]) -> (f64, Vec<f64>)) -> Vec<f64> {
    let mut here = start;
    let (mut cost, mut slope) = at(&here);
    let mut steps: VecDeque<Step> = VecDeque::with_capacity(MEMORY);
    for _ in 0..MOST_STEPS {
        let toward = direction(&slope, &steps);
        let Some((next, lower, next_slope)) = go_down(&here, cost, &slope, &toward, &at) else {
            break;
        };
        let moved = minus(&next, &here);
        let turned = minus(&next_slope, &slope);
        let bend = dot(&moved, &turned);
        if bend > f64::EPSILON {
            if steps.len() == MEMORY {
                steps.pop_front();
            }
            steps.push_back(Step {
                moved,
                turned,
                share: 1.0 / bend,
            });
        }
        let gained = cost - lower;
        (here, cost, slope) = (next, lower, next_slope);
        if gained <= SETTLED * cost.abs().max(1.0) {
            break;
        }
    }
    here
}
