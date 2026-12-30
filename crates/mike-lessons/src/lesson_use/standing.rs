use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::cuts::AN_APPLYING_ONE_COSTS;
use super::examples::Example;
use super::measure::Interval;
use super::resample::{by_sums, ratio};
use crate::lesson_cache::SelectionCall;
use crate::lesson_cache::selection_model::{ActiveSelection, SelectionModel};

const FAMILIES_TO_SEE_HARM: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Learnt {
    pub item_id: i64,
    pub family_id: i64,
    pub revision: i32,
    pub applied: Option<bool>,
    pub used: Option<bool>,
}

impl Learnt {
    pub fn of(row: &Example) -> Self {
        Self {
            item_id: row.item_id,
            family_id: row.family_id,
            revision: row.revision,
            applied: row.said.applied,
            used: row.said.used,
        }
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
pub struct InUse {
    pub fit_id: i64,
    pub learnt_until: DateTime<Utc>,
    pub learnt_from: usize,
    pub decided: usize,
    pub decided_right: usize,
    pub families: usize,
    pub worth: Option<Interval>,
}

fn not_seen_by<'a>(standing: &Standing, rows: &'a [Example]) -> Vec<(&'a Example, bool)> {
    let known: HashSet<i64> = standing
        .learnt_from
        .iter()
        .map(|learnt| learnt.family_id)
        .collect();
    rows.iter()
        .filter(|row| !row.only_trains && !known.contains(&row.family_id))
        .filter_map(|row| Some((row, row.said.applied?)))
        .collect()
}

fn is_right(call: SelectionCall, applied: bool) -> bool {
    (call == SelectionCall::Keep) == applied
}

fn worth(applied: bool) -> f64 {
    if applied { AN_APPLYING_ONE_COSTS } else { -1.0 }
}

fn mean_worth(rows: &[(&Example, f64)]) -> Option<Interval> {
    let [mean] = by_sums(
        rows,
        |(row, _)| row.family_id,
        |(row, worth)| [row.weight() * worth, row.weight()],
        |[worth, weights]| [ratio(*worth, *weights)],
    );
    mean
}

impl InUse {
    pub fn of(standing: &Standing, examples: &[Example]) -> Self {
        let fit = &standing.fit;
        let decided: Vec<(&Example, bool, SelectionCall)> = not_seen_by(standing, examples)
            .into_iter()
            .map(|(row, applied)| (row, applied, fit.model.judge(&row.inputs).1))
            .filter(|(_, _, call)| *call != SelectionCall::Ask)
            .collect();
        let worth: Vec<(&Example, f64)> = decided
            .iter()
            .map(|(row, applied, call)| match call {
                SelectionCall::Hold => (*row, -worth(*applied)),
                SelectionCall::Keep | SelectionCall::Ask => (*row, worth(*applied)),
            })
            .collect();
        let each: HashSet<i64> = decided.iter().map(|(row, _, _)| row.family_id).collect();
        Self {
            fit_id: fit.fit_id,
            learnt_until: fit.learnt_until,
            learnt_from: standing.learnt_from.len(),
            decided: decided.len(),
            decided_right: decided
                .iter()
                .filter(|(_, applied, call)| is_right(*call, *applied))
                .count(),
            families: each.len(),
            worth: mean_worth(&worth),
        }
    }

    pub fn retired(&self) -> Option<Retired> {
        let harms = self.families >= FAMILIES_TO_SEE_HARM
            && self.worth.is_some_and(|worth| worth.high < 0.0);
        harms.then(|| Retired {
            fit_id: self.fit_id,
            why: format!(
                "it does more harm than good in use: right on {} of {} lessons in {} sessions it did not learn from",
                self.decided_right, self.decided, self.families
            ),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeldOut {
    pub than_fit: Option<i64>,
    pub cases: usize,
    pub families: usize,
    pub decided: usize,
    pub decided_right: usize,
    pub right: usize,
    pub right_now: usize,
    pub right_if_always_the_same: usize,
    pub gained: Option<Interval>,
}

fn is_sent(call: SelectionCall, row: &Example) -> bool {
    match call {
        SelectionCall::Keep => true,
        SelectionCall::Hold => false,
        SelectionCall::Ask => row.was_chosen(),
    }
}

struct Compared<'a> {
    row: &'a Example,
    applied: bool,
    call: SelectionCall,
    new: bool,
    now: bool,
}

impl HeldOut {
    pub fn of(new: &SelectionModel, running: Option<&Standing>, test: &[Example]) -> Self {
        let rows: Vec<(&Example, bool)> = match running {
            Some(running) => not_seen_by(running, test),
            None => test
                .iter()
                .filter_map(|row| Some((row, row.said.applied?)))
                .collect(),
        };
        let compared: Vec<Compared<'_>> = rows
            .into_iter()
            .map(|(row, applied)| {
                let call = new.judge(&row.inputs).1;
                let now =
                    running.map_or(SelectionCall::Ask, |one| one.fit.model.judge(&row.inputs).1);
                Compared {
                    row,
                    applied,
                    call,
                    new: is_sent(call, row),
                    now: is_sent(now, row),
                }
            })
            .collect();
        let count =
            |is: &dyn Fn(&Compared<'_>) -> bool| compared.iter().filter(|one| is(one)).count();
        let applied = count(&|one| one.applied);
        let gains: Vec<(&Example, f64)> = compared
            .iter()
            .map(|one| {
                let more = f64::from(i8::from(one.new) - i8::from(one.now));
                (one.row, more * worth(one.applied))
            })
            .collect();
        let decided = |one: &Compared<'_>| one.call != SelectionCall::Ask;
        let each: HashSet<i64> = compared.iter().map(|one| one.row.family_id).collect();
        Self {
            than_fit: running.map(|one| one.fit.fit_id),
            cases: compared.len(),
            families: each.len(),
            decided: count(&decided),
            decided_right: count(&|one| decided(one) && is_right(one.call, one.applied)),
            right: count(&|one| one.new == one.applied),
            right_now: count(&|one| one.now == one.applied),
            right_if_always_the_same: applied.max(compared.len() - applied),
            gained: mean_worth(&gains),
        }
    }

    pub fn is_clearly_worse(&self) -> bool {
        self.families >= FAMILIES_TO_SEE_HARM && self.gained.is_some_and(|gained| gained.high < 0.0)
    }
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
