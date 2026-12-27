use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::examples::Example;
use super::keep::{KeepCheck, check_keep, lowest_keep};
use super::measure::Interval;
use super::resample::{by_sums, ratio};
use crate::lesson_cache::selection_model::{Cut, SelectionModel};

pub const LOSS_ALLOWED: f64 = 0.05;
pub const APPLIED_FAMILIES_TO_PROVE: usize = 75;
pub const USED_FAMILIES_TO_PROVE: usize = 75;
pub const APPLIED_FAMILIES_TO_CHOOSE: usize = 15;
const LOSS_AIMED_AT: f64 = 0.02;
const LEAST_SPARED: f64 = 0.10;
pub const AN_APPLYING_ONE_COSTS: f64 = 10.0;
const NEARLY_THE_MOST: f64 = 0.9;
pub const FAMILIES_TO_SEE_HARM: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proof {
    Proven,
    NoCut,
    TooFewAppliedFamilies,
    TooFewUsedFamilies,
    TooFewFamiliesOfKnownUse,
    HelpsLessThanToday,
    TooFewDrawnFamilies,
    TooFewFamiliesToday,
    LosesTooMuch,
    LosesUsedLessons,
    SparesTooLittle,
    NoBetterThanToday,
    CostsMoreThanToday,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HoldCheck {
    pub proof: Proof,
    pub below: Option<f64>,
    pub applied_families: usize,
    pub applied_families_wanted: usize,
    pub lost: Option<Interval>,
    pub used_families: usize,
    pub used_families_wanted: usize,
    pub used_lost: Option<Interval>,
    pub spared: Option<Interval>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scored<'a> {
    pub example: &'a Example,
    pub applicable: f64,
    pub decided: bool,
}

pub type Is = fn(&Example) -> bool;
type Weight = fn(&Example) -> f64;

pub const APPLIED: Is = |example| example.said.applied == Some(true);
pub const BESIDE: Is = |example| example.said.applied == Some(false);
pub const USED: Is = |example| example.said.used == Some(true);
pub const USE_KNOWN: Is =
    |example| example.said.used.is_some() || example.said.applied == Some(false);

pub fn scored<'a>(model: &SelectionModel, rows: &'a [Example], warm: bool) -> Vec<Scored<'a>> {
    rows.iter()
        .filter(|row| row.inputs.record.is_warm() == warm)
        .map(|example| Scored {
            example,
            applicable: model.chances(&example.inputs).worth(),
            decided: model.decides_about(&example.inputs),
        })
        .collect()
}

pub fn family(row: &Scored<'_>) -> i64 {
    row.example.family_id
}

fn families(rows: &[Scored<'_>], is: Is) -> usize {
    let found: HashSet<i64> = rows
        .iter()
        .filter(|row| is(row.example))
        .map(family)
        .collect();
    found.len()
}

pub fn weight_of<'r, 'a: 'r>(rows: impl Iterator<Item = &'r Scored<'a>>) -> f64 {
    rows.map(|row| row.example.weight()).sum()
}

pub fn cheapest_hold(rows: &[Scored<'_>]) -> Option<f64> {
    if families(rows, APPLIED) < APPLIED_FAMILIES_TO_CHOOSE {
        return None;
    }
    let steps = steps(rows);
    let allowed = || steps.iter().take_while(|step| step.lost <= LOSS_AIMED_AT);
    let most = allowed().map(|step| step.gained).fold(0.0, f64::max);
    allowed()
        .find(|step| step.gained > 0.0 && step.gained >= NEARLY_THE_MOST * most)
        .map(|step| step.below)
}

struct Step {
    below: f64,
    lost: f64,
    gained: f64,
}

fn steps(rows: &[Scored<'_>]) -> Vec<Step> {
    let mut order: Vec<&Scored<'_>> = rows.iter().collect();
    order.sort_by(|a, b| a.applicable.total_cmp(&b.applicable));
    let all_applied = weight_of(rows.iter().filter(|row| APPLIED(row.example))).max(1.0);
    let (mut lost, mut spared) = (0.0, 0.0);
    let mut last = f64::NEG_INFINITY;
    let mut steps: Vec<Step> = Vec::with_capacity(order.len());
    for row in order
        .into_iter()
        .filter(|row| row.decided && row.example.said.applied.is_some())
    {
        if row.applicable > last {
            steps.push(Step {
                below: f64::midpoint(last.max(0.0), row.applicable),
                lost: lost / all_applied,
                gained: spared - AN_APPLYING_ONE_COSTS * lost,
            });
        }
        last = row.applicable;
        if APPLIED(row.example) {
            lost += row.example.weight();
        } else {
            spared += row.example.weight();
        }
    }
    steps
}

fn shares_below(rows: &[Scored<'_>], below: f64, each: [(Is, Weight); 3]) -> [Option<Interval>; 3] {
    by_sums(
        rows,
        family,
        |row| {
            let is_held = row.decided && row.applicable < below;
            let [first, second, third] = each.map(|(is, weight)| {
                if is(row.example) {
                    weight(row.example)
                } else {
                    0.0
                }
            });
            let held = |weight: f64| if is_held { weight } else { 0.0 };
            [held(first), first, held(second), second, held(third), third]
        },
        |[first, of_first, second, of_second, third, of_third]| {
            [
                ratio(*first, *of_first),
                ratio(*second, *of_second),
                ratio(*third, *of_third),
            ]
        },
    )
}

pub fn check_hold(rows: &[Scored<'_>], below: Option<f64>) -> HoldCheck {
    let (applied, used) = (families(rows, APPLIED), families(rows, USED));
    let [lost, used_lost, spared] = below.map_or([None; 3], |below| {
        let of_each: [(Is, Weight); 3] = [
            (APPLIED, Example::weight),
            (USED, Example::weight_of_use),
            (BESIDE, Example::weight),
        ];
        shares_below(rows, below, of_each)
    });
    let lost = lost.map(|lost| lost.no_narrower_than(applied));
    let used_lost = used_lost.map(|lost| lost.no_narrower_than(used));
    let proof = match (below, lost, spared) {
        (None, _, _) => Proof::NoCut,
        _ if applied < APPLIED_FAMILIES_TO_PROVE => Proof::TooFewAppliedFamilies,
        _ if used < USED_FAMILIES_TO_PROVE => Proof::TooFewUsedFamilies,
        (_, Some(lost), _) if lost.high > LOSS_ALLOWED => Proof::LosesTooMuch,
        _ if used_lost.is_none_or(|lost| lost.high > LOSS_ALLOWED) => Proof::LosesUsedLessons,
        (_, Some(_), Some(spared)) if spared.low >= LEAST_SPARED => Proof::Proven,
        _ => Proof::SparesTooLittle,
    };
    HoldCheck {
        proof,
        below,
        applied_families: applied,
        applied_families_wanted: APPLIED_FAMILIES_TO_PROVE,
        lost,
        used_families: used,
        used_families_wanted: USED_FAMILIES_TO_PROVE,
        used_lost,
        spared,
    }
}

impl HoldCheck {
    pub fn harms(&self) -> bool {
        let seen = [
            (self.lost, self.applied_families),
            (self.used_lost, self.used_families),
        ];
        seen.into_iter().any(|(lost, families)| {
            families >= FAMILIES_TO_SEE_HARM && lost.is_some_and(|lost| lost.low > LOSS_ALLOWED)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChosenOn {
    pub families: usize,
    pub wanted: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CutCheck {
    pub chosen_on: ChosenOn,
    pub hold: HoldCheck,
    pub keep: KeepCheck,
}

impl CutCheck {
    pub fn proven(&self) -> Cut {
        Cut {
            hold_below: self.hold.below.filter(|_| self.hold.proof == Proof::Proven),
            keep: self.keep.proven(),
        }
    }
}

pub fn choose_and_prove(
    model: &SelectionModel,
    (calibration, test): (&[Example], &[Example]),
    warm: bool,
) -> CutCheck {
    let chosen_on = scored(model, calibration, warm);
    let proven_on = scored(model, test, warm);
    let below = cheapest_hold(&chosen_on);
    let from = lowest_keep(&chosen_on).map(|from| below.map_or(from, |below| from.max(below)));
    CutCheck {
        chosen_on: ChosenOn {
            families: families(&chosen_on, APPLIED),
            wanted: APPLIED_FAMILIES_TO_CHOOSE,
        },
        hold: check_hold(&proven_on, below),
        keep: check_keep(&proven_on, from),
    }
}

#[cfg(test)]
#[path = "cuts_tests.rs"]
mod tests;
