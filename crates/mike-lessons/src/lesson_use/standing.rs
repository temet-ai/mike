use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::cuts::{AN_APPLYING_ONE_COSTS, HoldCheck, LOSS_ALLOWED, check_hold, scored};
use super::examples::Example;
use super::keep::{KeptCheck, check_kept};
use super::measure::Interval;
use super::partition::families;
use super::resample::{by_sums, ratio};
use crate::lesson_cache::SelectionCall;
use crate::lesson_cache::selection_model::{ActiveSelection, Cut, SelectionModel};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Learnt {
    pub item_id: i64,
    pub family_id: i64,
    pub revision: i32,
    pub applied: Option<bool>,
    pub used: Option<bool>,
}

impl Learnt {
    pub fn what(examples: &[Example], train: &[Example]) -> Vec<Self> {
        let trained: HashSet<i64> = train.iter().map(|row| row.item_id).collect();
        examples
            .iter()
            .filter(|row| !row.only_trains || trained.contains(&row.item_id))
            .map(Self::of)
            .collect()
    }

    pub fn of(row: &Example) -> Self {
        Self {
            item_id: row.item_id,
            family_id: row.family_id,
            revision: row.revision,
            applied: row.said.applied,
            used: row.said.used,
        }
    }

    fn still_stands(&self, now: Option<&&Example>) -> bool {
        let same = |then: Option<bool>, now: Option<bool>| then.is_none() || then == now;
        now.is_some_and(|now| {
            now.family_id == self.family_id
                && same(self.applied, now.said.applied)
                && same(self.used, now.said.used)
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Standing {
    pub fit: ActiveSelection,
    pub learnt_from: Vec<Learnt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Retired {
    pub fit_id: i64,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Slice {
    pub hold: HoldCheck,
    pub keep: KeptCheck,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StandingCheck {
    pub fit_id: i64,
    pub learnt_until: DateTime<Utc>,
    pub learnt_from: usize,
    pub withdrawn: usize,
    pub fresh_rows: usize,
    pub fresh_families: usize,
    pub warm: Slice,
    pub cold: Slice,
}

pub fn withdrawn(standing: &[Standing], examples: &[Example]) -> Vec<Retired> {
    standing
        .iter()
        .filter_map(|one| {
            let why = evidence_fault(one.learnt_from.len(), gone(one, examples))?;
            Some(Retired {
                fit_id: one.fit.fit_id,
                why,
            })
        })
        .collect()
}

fn gone(standing: &Standing, examples: &[Example]) -> usize {
    let now: HashMap<i64, &Example> = examples.iter().map(|row| (row.item_id, row)).collect();
    let is_gone = |learnt: &&Learnt| !learnt.still_stands(now.get(&learnt.item_id));
    standing.learnt_from.iter().filter(is_gone).count()
}

fn evidence_fault(learnt_from: usize, withdrawn: usize) -> Option<String> {
    if learnt_from == 0 {
        return Some("the cases it learnt from are not on record".to_owned());
    }
    (withdrawn > 0).then(|| {
        format!(
            "{withdrawn} of the {learnt_from} cases it learnt from were withdrawn or now say something else"
        )
    })
}

pub fn not_seen_by(standing: &Standing, examples: &[Example], newest: &[Example]) -> Vec<Example> {
    let learnt_until = standing.fit.learnt_until;
    let known: HashSet<i64> = examples
        .iter()
        .filter(|row| !row.only_trains && row.supplied_at <= learnt_until)
        .map(|row| row.family_id)
        .chain(standing.learnt_from.iter().map(|learnt| learnt.family_id))
        .collect();
    newest
        .iter()
        .filter(|row| !row.only_trains && !known.contains(&row.family_id))
        .cloned()
        .collect()
}

impl StandingCheck {
    pub fn of(standing: &Standing, examples: &[Example], newest: &[Example]) -> Self {
        let fit = &standing.fit;
        let fresh = not_seen_by(standing, examples, newest);
        let slice = |warm, cut: Cut| {
            let rows = scored(&fit.model, &fresh, warm);
            Slice {
                hold: check_hold(&rows, cut.hold_below),
                keep: check_kept(&rows, cut.keep),
            }
        };
        Self {
            fit_id: fit.fit_id,
            learnt_until: fit.learnt_until,
            learnt_from: standing.learnt_from.len(),
            withdrawn: gone(standing, examples),
            fresh_rows: fresh.len(),
            fresh_families: families(&fresh).len(),
            warm: slice(true, fit.model.cuts.warm),
            cold: slice(false, fit.model.cuts.cold),
        }
    }

    pub fn fault(&self) -> Option<String> {
        let slices = [("warm", &self.warm), ("cold", &self.cold)];
        let on_fresh_cases = slices.into_iter().find_map(|(name, slice)| {
            let what = if slice.hold.harms() {
                format!(
                    "it holds back more than {:.0}% of the lessons that apply",
                    100.0 * LOSS_ALLOWED
                )
            } else if slice.keep.applies_less {
                "what it sends without asking applies less often than what the reader sent".to_owned()
            } else if slice.keep.helps_less {
                "what it sends without asking is used less often than what the reader sent".to_owned()
            } else if slice.keep.costs_more {
                "more of the text it sends without asking is beside the work than of what the reader sent".to_owned()
            } else {
                return None;
            };
            Some(format!("{what} ({name}, on sessions it did not learn from)"))
        });
        evidence_fault(self.learnt_from, self.withdrawn).or(on_fresh_cases)
    }

    pub fn retired(&self) -> Option<Retired> {
        Some(Retired {
            fit_id: self.fit_id,
            why: self.fault()?,
        })
    }
}

fn sent(call: SelectionCall, when_asked: f64) -> f64 {
    match call {
        SelectionCall::Keep => 1.0,
        SelectionCall::Hold => 0.0,
        SelectionCall::Ask => when_asked,
    }
}

fn when_asked(running: &ActiveSelection, call: SelectionCall, row: &Example, applied: bool) -> f64 {
    let was_not_asked = call == SelectionCall::Keep && row.supplied_at > running.learnt_until;
    let bar = running
        .model
        .cuts
        .of(row.inputs.record)
        .keep
        .map(|keep| keep.bar)
        .filter(|_| was_not_asked && row.was_chosen());
    match bar {
        Some(bar) if applied => bar.reader_sends_applied,
        Some(bar) => bar.reader_sends_beside,
        None => f64::from(u8::from(row.was_chosen())),
    }
}

pub fn worth_more_by(
    new: &SelectionModel,
    running: &ActiveSelection,
    rows: &[Example],
) -> Option<Interval> {
    let gains: Vec<(i64, f64, f64)> = rows
        .iter()
        .filter_map(|row| {
            let applied = row.said.applied?;
            let worth = if applied { AN_APPLYING_ONE_COSTS } else { -1.0 };
            let (now, then) = (new.judge(&row.inputs).1, running.model.judge(&row.inputs).1);
            let asked = when_asked(running, then, row, applied);
            let gain = worth * (sent(now, asked) - sent(then, asked));
            Some((row.family_id, row.weight(), gain))
        })
        .collect();
    let [gained] = by_sums(
        &gains,
        |(family, _, _)| *family,
        |(_, weight, gain)| [weight * gain, *weight],
        |[gained, weights]| [ratio(*gained, *weights)],
    );
    gained
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
