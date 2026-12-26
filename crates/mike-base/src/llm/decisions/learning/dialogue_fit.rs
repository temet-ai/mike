use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::case::{Case, Inputs};
use super::dialogue::{ENCODER, PREFIX};
use super::fit::{Fitted, fit};
use super::policy::Policy;

fn anchor(train: &[&Case]) -> Option<String> {
    if !train.iter().any(|case| has(case, PREFIX)) {
        return None;
    }
    ["prompt", "assistant", "reply", "lesson"]
        .into_iter()
        .map(|role| format!("{PREFIX}{role}."))
        .map(|prefix| {
            let present = train.iter().filter(|case| has(case, &prefix)).count();
            (prefix, present)
        })
        .filter(|(_, count)| *count > 0)
        .max_by_key(|(_, count)| *count)
        .map(|(role, _)| role)
}

fn has(case: &Case, prefix: &str) -> bool {
    matches!(&case.inputs, Inputs::Plain(named)
        if named.range::<str, _>((std::ops::Bound::Included(prefix), std::ops::Bound::Unbounded))
            .next().is_some_and(|(name, _)| name.starts_with(prefix)))
}

fn covers(training: &[&Case], available: &[&Case], minimum: usize) -> bool {
    let mut groups: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    for case in available {
        groups.entry(&case.target).or_default().insert(case.group);
    }
    groups.len() >= 2
        && training.iter().all(|case| {
            groups
                .get(case.target.as_str())
                .is_some_and(|seen| seen.len() >= minimum)
        })
}

fn without_vectors(cases: &[&Case]) -> Vec<Case> {
    cases
        .iter()
        .map(|case| {
            let mut copy = (*case).clone();
            if let Inputs::Plain(named) = &mut copy.inputs {
                named.retain(|name, _| !name.starts_with(PREFIX));
            }
            copy
        })
        .collect()
}

pub(super) fn choose(
    train: &[&Case],
    calibration: &[&Case],
    policy: &Policy,
) -> Option<(Fitted, Option<Value>)> {
    let Some(role) = anchor(train) else {
        return fit(train, calibration).map(|fitted| (fitted, None));
    };
    let with_vectors: Vec<_> = train
        .iter()
        .copied()
        .filter(|case| has(case, &role))
        .collect();
    let held = calibration.iter().filter(|case| has(case, &role)).count();
    let plain = without_vectors(train);
    let ordinary = fit(&plain.iter().collect::<Vec<_>>(), calibration);
    let supported =
        held >= policy.class_examples() && covers(train, &with_vectors, policy.class_examples());
    let contextual = supported
        .then(|| fit(&with_vectors, calibration))
        .flatten()
        .filter(|fitted| {
            fitted
                .model
                .inputs
                .iter()
                .any(|input| input.always && input.name.starts_with(&role))
        });
    let loss = |fit: &Fitted| fit.calibration_log_loss;
    let selected = contextual.as_ref().is_some_and(|fit| {
        ordinary
            .as_ref()
            .is_none_or(|usual| loss(fit) < loss(usual))
    });
    let report = json!({
        "encoder": ENCODER,
        "required_role": role.trim_start_matches(PREFIX).trim_end_matches('.'),
        "train_with_vectors": with_vectors.len(),
        "calibration_with_vectors": held,
        "ordinary_log_loss": ordinary.as_ref().map(loss),
        "with_vectors_log_loss": contextual.as_ref().map(loss),
        "selected": selected
    });
    let winner = if selected { contextual } else { ordinary };
    Some((winner?, Some(report)))
}
