use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::challenger::choose;
use super::examples::Example;
use super::fit::{heads, loss};
use super::partition::Parts;
use crate::lesson_cache::selection_model::SelectionModel;

const PERCENT: [usize; 3] = [25, 50, 100];
const WHOLE: usize = 100;
const OF_EACH_TO_LEARN: usize = 5;
const YES_FROM: f64 = 0.5;
const TOO_FEW: &str = "nothing can be learned from so few cases";
const NOTHING_NEWER: &str = "there is no newer case to test on";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    pub measured: bool,
    pub percent: usize,
    pub groups: usize,
    pub cases: usize,
    #[serde(flatten)]
    pub tested: Option<Tested>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Tested {
    pub test_right: usize,
    pub test_right_if_always_the_same: usize,
    pub test_right_by_the_best_fixed_answer: usize,
    pub test_cases: usize,
    pub test_groups: usize,
    pub test_whole_cases: usize,
    pub test_log_loss: f64,
}

struct Case<'a> {
    row: &'a Example,
    applied: bool,
}

fn settled(rows: &[Example]) -> Vec<Case<'_>> {
    rows.iter()
        .filter_map(|row| {
            let applied = row.said.applied?;
            Some(Case { row, applied })
        })
        .collect()
}

fn oldest_known_first(train: &[Case<'_>]) -> Vec<i64> {
    let mut known: HashMap<i64, DateTime<Utc>> = HashMap::new();
    for case in train {
        let at = known
            .entry(case.row.family_id)
            .or_insert(case.row.available_at);
        *at = (*at).max(case.row.available_at);
    }
    let mut order: Vec<(DateTime<Utc>, i64)> =
        known.into_iter().map(|(family, at)| (at, family)).collect();
    order.sort_unstable();
    order.into_iter().map(|(_, family)| family).collect()
}

fn usual_answer(cases: &[Case<'_>]) -> Option<bool> {
    let applied = cases.iter().filter(|case| case.applied).count();
    let beside = cases.len() - applied;
    (applied.min(beside) >= OF_EACH_TO_LEARN).then_some(applied >= beside)
}

fn tested(model: &SelectionModel, usual: bool, test: &[Case<'_>]) -> Tested {
    let chance = |case: &Case<'_>| model.chances(&case.row.inputs).applicable;
    let right = |says: &dyn Fn(&Case<'_>) -> bool| {
        test.iter()
            .filter(|case| says(case) == case.applied)
            .count()
    };
    let lost: f64 = test
        .iter()
        .map(|case| loss(chance(case), case.applied))
        .sum();
    let groups: HashSet<i64> = test.iter().map(|case| case.row.family_id).collect();
    Tested {
        test_right: right(&|case| chance(case) >= YES_FROM),
        test_right_if_always_the_same: right(&|_| usual),
        test_right_by_the_best_fixed_answer: right(&|_| true).max(right(&|_| false)),
        test_cases: test.len(),
        test_groups: groups.len(),
        test_whole_cases: test.len(),
        test_log_loss: lost / test.len().max(1) as f64,
    }
}

struct Known<'a> {
    train: &'a [Example],
    calibration: &'a [Example],
    test: &'a [Example],
}

pub fn curve_of(split: &Parts, made: &SelectionModel) -> Vec<Step> {
    let known = Known {
        train: &split.train,
        calibration: &split.calibration,
        test: &split.test,
    };
    steps(&known, Some(made))
}

pub fn trial(split: &Parts) -> Vec<Step> {
    let before_the_test: Vec<Example> = split
        .train
        .iter()
        .chain(&split.calibration)
        .cloned()
        .collect();
    let known = Known {
        train: &before_the_test,
        calibration: &[],
        test: &split.test,
    };
    steps(&known, None)
}

fn steps(known: &Known<'_>, made: Option<&SelectionModel>) -> Vec<Step> {
    let train = settled(known.train);
    if train.is_empty() {
        return Vec::new();
    }
    let test = settled(known.test);
    let order = oldest_known_first(&train);
    let of_part = |percent: usize| {
        let families = order.iter().take(order.len() * percent / WHOLE);
        let families: HashSet<i64> = families.copied().collect();
        let rows = known.train.iter();
        let rows = rows.filter(|row| families.contains(&row.family_id));
        rows.cloned().collect::<Vec<Example>>()
    };
    PERCENT
        .into_iter()
        .map(|percent| {
            let part = of_part(percent);
            let made = made.filter(|_| percent == WHOLE);
            step(percent, &part, (known, &test), made)
        })
        .collect()
}

fn step(
    percent: usize,
    part: &[Example],
    (known, test): (&Known<'_>, &[Case<'_>]),
    made: Option<&SelectionModel>,
) -> Step {
    let cases = settled(part);
    let groups: HashSet<i64> = cases.iter().map(|case| case.row.family_id).collect();
    let usual = usual_answer(&cases);
    let result = usual.filter(|_| !test.is_empty()).map(|usual| {
        let model = made
            .cloned()
            .unwrap_or_else(|| choose(heads(part), (known.calibration, known.test)).model);
        tested(&model, usual, test)
    });
    let why = if usual.is_none() {
        TOO_FEW
    } else {
        NOTHING_NEWER
    };
    Step {
        measured: result.is_some(),
        percent,
        groups: groups.len(),
        cases: cases.len(),
        why: result.is_none().then_some(why),
        tested: result,
    }
}

#[cfg(test)]
#[path = "curve_tests.rs"]
mod tests;
