use std::collections::BTreeMap;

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

fn effect(seen: &[Seen<'_>], from: f64, policy: &Policy) -> Option<f64> {
    let mut whole = 0.0;
    let mut by_answer: BTreeMap<&str, (usize, i64)> = BTreeMap::new();
    for case in seen {
        let decides = case.read.reaches && case.read.confidence >= from;
        let answer = if decides {
            case.read.answer.as_str()
        } else {
            case.before
        };
        if decides && policy.never_allowed(case.target, answer).is_some() {
            return None;
        }
        whole += cost(&policy.error_costs, case.target, answer);
        let (cases, gained) = by_answer.entry(case.target).or_default();
        *cases += 1;
        *gained += i64::from(answer == case.target) - i64::from(case.before == case.target);
    }
    let kept = by_answer
        .iter()
        .all(|(answer, (cases, gained))| -(*gained as f64) <= policy.may_lose(answer, *cases));
    kept.then_some(whole)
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
    std::iter::once(0.0)
        .chain(steps.into_iter().step_by(every))
        .map(|from| from.max(least))
        .filter_map(|from| effect(&seen, from, policy).map(|cost| (cost, from)))
        .fold((f64::INFINITY, NEVER), |best, found| {
            if found.0 < best.0 { found } else { best }
        })
        .1
}
