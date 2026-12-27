use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::case::{Case, groups_in};
use super::compare::Pair;
use super::fit::{fit, log_loss};
use super::model::{Kind, Model};
use super::policy::Policy;
use super::reading::{Reader, Reading};
use super::simple::{SimpleRule, commonest_answer};
use super::split::Split;

const BINS: usize = 5;
const CURVE: [usize; 2] = [25, 50];

pub fn pairs(
    cases: &[&Case],
    reader: Reader,
    model: &Model,
    in_force: Option<&Model>,
) -> Vec<Pair> {
    cases
        .iter()
        .map(|case| {
            let known = match reader {
                Reader::OneAnswer => true,
                Reader::InItsCall(_) => case.beside.is_some(),
                Reader::WholeCall(_) => case.ask.is_some(),
            };
            let applied = |candidate: &Model| {
                let reading = reader.read(candidate, case)?;
                if reading.reaches && reading.confidence >= candidate.decides_from {
                    Some(reading.answer)
                } else {
                    case.incumbent.clone()
                }
            };
            Pair {
                group: case.group,
                target: case.target.clone(),
                kind: case.answer_kind().to_owned(),
                before: in_force.map_or_else(|| case.incumbent.clone().filter(|_| known), applied),
                after: applied(model),
            }
        })
        .collect()
}

pub fn never_allowed(
    cases: &[&Case],
    reader: Reader,
    model: &Model,
    policy: &Policy,
) -> Option<String> {
    cases
        .iter()
        .find_map(|case| policy.never_allowed(&case.target, &reader.decided(model, case)?))
}

pub fn against_rule(cases: &[&Case], model: &Model, rule: &SimpleRule) -> Vec<Pair> {
    cases
        .iter()
        .map(|case| Pair {
            group: case.group,
            target: case.target.clone(),
            kind: case.answer_kind().to_owned(),
            before: rule.answer(&case.inputs),
            after: model.tell(&case.inputs).map(|told| told.answer),
        })
        .collect()
}

pub fn alone(cases: &[&Case], reader: Reader, model: &Model) -> Value {
    let told: Vec<(&&Case, Reading)> = cases
        .iter()
        .filter_map(|case| Some((case, reader.read(model, case)?)))
        .collect();
    let right = |some: &mut dyn Iterator<Item = &(&&Case, Reading)>| {
        some.filter(|(case, told)| told.answer == case.target)
            .count()
    };
    let decided: Vec<_> = told
        .iter()
        .filter(|(_, read)| read.reaches && read.confidence >= model.decides_from)
        .collect();
    let bins: Vec<Value> = (0..BINS)
        .filter_map(|bin| {
            let of_bin: Vec<_> = told
                .iter()
                .filter(|(_, told)| ((told.confidence * BINS as f64) as usize).min(BINS - 1) == bin)
                .collect();
            let said: f64 = of_bin.iter().map(|(_, told)| told.confidence).sum();
            (!of_bin.is_empty()).then(|| {
                json!({
                    "cases": of_bin.len(),
                    "said": said / of_bin.len() as f64,
                    "right": right(&mut of_bin.iter().copied()) as f64 / of_bin.len() as f64,
                })
            })
        })
        .collect();
    json!({
        "cases": cases.len(),
        "answered": told.len(),
        "right": right(&mut told.iter()),
        "decided": decided.len(),
        "decided_right": right(&mut decided.iter().copied()),
        "coverage": decided.len() as f64 / cases.len().max(1) as f64,
        "log_loss": log_loss(model, cases),
        "reliability": bins,
    })
}

fn point_of_the_curve(
    model: &Model,
    percent: usize,
    trained_on: &[&Case],
    test: &[&Case],
) -> Value {
    let right = test
        .iter()
        .filter(|case| {
            model
                .tell(&case.inputs)
                .is_some_and(|told| told.answer == case.target)
        })
        .count();
    let mut point = json!({
        "measured": true,
        "percent": percent,
        "groups": groups_in(trained_on).len(),
        "cases": trained_on.len(),
        "test_log_loss": log_loss(model, test),
        "test_right": right,
        "test_cases": test.len(),
        "test_groups": groups_in(test).len(),
        "test_whole_cases": test.iter().filter(|case| case.whole_point).count(),
    });
    if model.kind != Kind::Ranked
        && let Some(rule) = commonest_answer(trained_on)
    {
        point["test_right_if_always_the_same"] = rule.right(test).into();
    }
    point
}

// A family enters the curve when its last training outcome is available. Database
// insertion order can differ from observation order, especially after backfill.
fn by_availability(train: &[&Case]) -> Vec<usize> {
    let mut seen = BTreeMap::new();
    for case in train {
        let at = seen.entry(case.group).or_insert(case.known_at);
        *at = (*at).max(case.known_at);
    }
    let mut groups: Vec<_> = seen.into_iter().collect();
    groups.sort_unstable_by_key(|&(group, at)| (at, group));
    groups.into_iter().map(|(group, _)| group).collect()
}

// Show progress on naturally observed cases before enough independent reviews
// exist. Never read the representative test or the reserved answers for this
// diagnostic, and return only aggregate measurements, not a deployable model.
pub fn early_curve(split: &Split<'_>) -> Option<Vec<Value>> {
    let mut observed = split.clone();
    let ordinary = |case: &&Case| !case.whole_point && !case.source.starts_with("blind_check");
    observed.train.retain(ordinary);
    observed.calibration.retain(ordinary);
    observed.test.retain(ordinary);
    let ranked = observed.train.iter().any(|case| case.inputs.is_ranked());
    let first = observed.train.first()?;
    let two_answers = observed
        .train
        .iter()
        .any(|case| case.target != first.target);
    if (!ranked && !two_answers)
        || groups_in(&observed.train).len() < 2
        || observed.calibration.is_empty()
        || observed.test.is_empty()
    {
        return None;
    }
    let fitted = fit(&observed.train, &observed.calibration)?;
    Some(curve(&observed, &observed.calibration, &fitted.model))
}

pub fn curve(split: &Split<'_>, calibration: &[&Case], whole: &Model) -> Vec<Value> {
    let groups = by_availability(&split.train);
    let part_of_it = |percent: usize| {
        let groups = groups.iter().take(groups.len() * percent / 100);
        let groups: BTreeSet<usize> = groups.copied().collect();
        let some: Vec<&Case> = split
            .train
            .iter()
            .filter(|case| groups.contains(&case.group))
            .copied()
            .collect();
        match fit(&some, calibration) {
            Some(fitted) => point_of_the_curve(&fitted.model, percent, &some, &split.test),
            None => json!({
                "measured": false,
                "percent": percent,
                "groups": groups.len(),
                "cases": some.len(),
                "why": "nothing can be learned from so few cases",
            }),
        }
    };
    let mut curve: Vec<Value> = CURVE.into_iter().map(part_of_it).collect();
    curve.push(point_of_the_curve(whole, 100, &split.train, &split.test));
    curve
}

pub fn slowest_micros(model: &Model, cases: &[&Case]) -> u64 {
    let mut took: Vec<u128> = cases
        .iter()
        .map(|case| {
            let started = std::time::Instant::now();
            std::hint::black_box(model.tell(&case.inputs));
            started.elapsed().as_nanos().div_ceil(1_000)
        })
        .collect();
    took.sort_unstable();
    let at = (took.len() * 95).div_ceil(100).saturating_sub(1);
    took.get(at)
        .and_then(|micros| u64::try_from(*micros).ok())
        .unwrap_or(0)
}
