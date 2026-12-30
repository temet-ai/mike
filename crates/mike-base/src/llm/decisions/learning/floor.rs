use super::case::Case;
use super::compare::cost;
use super::fit::NEVER;
use super::model::Model;
use super::policy::Policy;
use super::reading::{Reader, Reading};

const WITHOUT_COMPARISON: f64 = 0.8;
const ENOUGH_TO_CHOOSE: usize = 20;
const STEPS: usize = 40;

struct Seen<'a> {
    read: Reading,
    target: &'a str,
    before: &'a str,
}

fn seen<'a>(model: &Model, reader: Reader, cases: &[&'a Case]) -> Vec<Seen<'a>> {
    cases
        .iter()
        .filter_map(|case| {
            Some(Seen {
                read: reader.read(model, case)?,
                target: &case.target,
                before: case.incumbent.as_deref()?,
            })
        })
        .collect()
}

#[derive(Default)]
struct Effect {
    cost: f64,
    forbidden: usize,
}

fn effect(seen: &[Seen<'_>], from: f64, policy: &Policy) -> Effect {
    seen.iter().fold(Effect::default(), |mut effect, case| {
        let decides = case.read.reaches && case.read.confidence >= from;
        let answer = if decides {
            case.read.answer.as_str()
        } else {
            case.before
        };
        effect.cost += cost(&policy.error_costs, case.target, answer);
        effect.forbidden += usize::from(policy.is_forbidden(case.target, answer));
        effect
    })
}

pub fn decides_from(model: &Model, reader: Reader, calibration: &[&Case], policy: &Policy) -> f64 {
    let least = policy.min_confidence.unwrap_or(0.0);
    let seen = seen(model, reader, calibration);
    if seen.len() < ENOUGH_TO_CHOOSE {
        return least.max(WITHOUT_COMPARISON);
    }
    let mut steps: Vec<f64> = seen.iter().map(|case| case.read.confidence).collect();
    steps.sort_by(f64::total_cmp);
    let every = steps.len().div_ceil(STEPS);
    let today = effect(&seen, NEVER, policy);
    std::iter::once(0.0)
        .chain(steps.into_iter().step_by(every))
        .map(|from| from.max(least))
        .map(|from| (effect(&seen, from, policy), from))
        .filter(|(found, _)| found.cost <= today.cost && found.forbidden <= today.forbidden)
        .min_by(|(one, _), (other, _)| one.cost.total_cmp(&other.cost))
        .map_or(NEVER, |(_, from)| from)
}
