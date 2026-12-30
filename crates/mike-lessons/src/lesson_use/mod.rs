pub mod curve;
pub mod cuts;
pub mod evidence;
pub mod examples;
pub mod fit;
pub mod ledger;
pub mod measure;
pub mod part;
pub mod partition;
pub mod resample;
pub mod research;
pub mod standing;
pub mod sync;

#[cfg(test)]
pub mod test_data;

#[cfg(test)]
mod readings_tests;
#[cfg(test)]
mod refit_tests;

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::lesson_cache::selection_model::SelectionModel;
use curve::{Step, curve_of};
use cuts::learn;
use examples::{Example, manifest};
use partition::{LeftOut, families, parts};
use standing::{HeldOut, InUse, Learnt, Retired, Standing};

pub const LEAST_OF_EACH: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    InForce,
    KeptWhatRuns,
    TookBack,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Refit {
    pub known_at: DateTime<Utc>,
    pub manifest: String,
    pub decision: Decision,
    pub reason: String,
    pub model: SelectionModel,
    pub report: Report,
    pub retired: Vec<Retired>,
    pub learnt_from: Vec<Learnt>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub train: Part,
    pub test: Part,
    pub left_out: LeftOut,
    pub of_each_wanted: usize,
    pub held_out: HeldOut,
    pub in_use: Vec<InUse>,
    pub learning_curve: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Part {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub rows: usize,
    pub families: usize,
    pub families_where_known: usize,
    pub lessons: usize,
    pub warm: usize,
    pub drawn: usize,
    pub kept_back: usize,
    pub rebuilt: usize,
    pub read_by_a_session: usize,
    pub applied: usize,
    pub beside: usize,
    pub used: usize,
    pub ignored: usize,
    pub only_use_known: usize,
    pub effective_rows: f64,
}

impl Part {
    fn of(rows: &[Example]) -> Self {
        let count = |is: &dyn Fn(&Example) -> bool| rows.iter().filter(|row| is(row)).count();
        let lessons: HashSet<i64> = rows.iter().map(|row| row.lesson_id).collect();
        let weights: f64 = rows.iter().map(Example::weight).sum();
        let squares: f64 = rows.iter().map(|row| row.weight().powi(2)).sum();
        Self {
            from: rows.first().map(|row| row.supplied_at),
            to: rows.last().map(|row| row.supplied_at),
            rows: rows.len(),
            families: families(rows).len(),
            families_where_known: rows
                .iter()
                .filter(|row| row.said.applied.is_some())
                .map(|row| row.family_id)
                .collect::<HashSet<i64>>()
                .len(),
            lessons: lessons.len(),
            warm: count(&|row| row.inputs.record.is_warm()),
            drawn: count(&Example::was_drawn),
            kept_back: count(&|row| row.kept_back),
            rebuilt: count(&|row| row.rebuilt),
            read_by_a_session: count(&Example::is_a_reading),
            applied: count(&Example::applied),
            beside: count(&|row| row.said.applied == Some(false)),
            used: count(&|row| row.said.used == Some(true)),
            ignored: count(&|row| row.said.used == Some(false)),
            only_use_known: count(&|row| row.said.applied.is_none()),
            effective_rows: if squares > 0.0 {
                weights * weights / squares
            } else {
                0.0
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TooLittle {
    pub manifest: String,
    pub train: Part,
    pub test: Part,
    pub left_out: LeftOut,
    pub of_each_wanted: usize,
    pub in_use: Vec<InUse>,
    pub learning_curve: Vec<Step>,
}

impl TooLittle {
    pub fn retired(&self) -> Vec<Retired> {
        self.in_use.iter().filter_map(InUse::retired).collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Fitted(Box<Refit>),
    TooLittle(Box<TooLittle>),
}

pub fn refit(examples: &[Example], standing: &[Standing], known_at: DateTime<Utc>) -> Outcome {
    let split = parts(examples, known_at);
    let train = Part::of(&split.train);
    let in_use: Vec<InUse> = standing
        .iter()
        .map(|one| InUse::of(one, examples))
        .collect();
    if train.applied.min(train.beside) < LEAST_OF_EACH {
        return Outcome::TooLittle(Box::new(TooLittle {
            manifest: manifest(examples),
            train,
            test: Part::of(&split.test),
            left_out: split.left_out,
            of_each_wanted: LEAST_OF_EACH,
            in_use,
            learning_curve: curve_of(&split, None),
        }));
    }
    let model = learn(&split.train);
    let harmful: Vec<Retired> = in_use.iter().filter_map(InUse::retired).collect();
    let running = standing
        .iter()
        .find(|one| harmful.iter().all(|gone| gone.fit_id != one.fit.fit_id));
    let held_out = HeldOut::of(&model, running, &split.test);
    let (decision, reason) = decide(&model, &held_out, &harmful);
    let retired = if decision == Decision::InForce {
        replaced(standing, harmful)
    } else {
        harmful
    };
    Outcome::Fitted(Box::new(Refit {
        known_at,
        manifest: manifest(examples),
        decision,
        reason,
        retired,
        learnt_from: split.train.iter().map(Learnt::of).collect(),
        report: Report {
            train,
            test: Part::of(&split.test),
            left_out: split.left_out,
            of_each_wanted: LEAST_OF_EACH,
            held_out,
            in_use,
            learning_curve: curve_of(&split, Some(&model)),
        },
        model,
    }))
}

fn replaced(standing: &[Standing], harmful: Vec<Retired>) -> Vec<Retired> {
    let is_harmful = |one: &&Standing| harmful.iter().any(|gone| gone.fit_id == one.fit.fit_id);
    let others: Vec<Retired> = standing
        .iter()
        .filter(|one| !is_harmful(one))
        .map(|one| Retired {
            fit_id: one.fit.fit_id,
            why: "a newer fit took its place".to_owned(),
        })
        .collect();
    harmful.into_iter().chain(others).collect()
}

fn decide(model: &SelectionModel, on: &HeldOut, harmful: &[Retired]) -> (Decision, String) {
    let right = format!(
        "right on {} of the {} newest lessons it did not learn from, against {} for what ran until now",
        on.right, on.cases, on.right_now
    );
    let why_not = if !model.cuts.decides() {
        Some("the new fit is not sure of any lesson".to_owned())
    } else if on.is_clearly_worse() {
        Some(format!(
            "the new fit is clearly worse than what runs: {right}"
        ))
    } else {
        None
    };
    let gone: String = harmful
        .iter()
        .map(|gone| format!("fit {} goes out: {}. ", gone.fit_id, gone.why))
        .collect();
    match why_not {
        None => (Decision::InForce, format!("{gone}{right}")),
        Some(why) if gone.is_empty() => (Decision::KeptWhatRuns, why),
        Some(why) => (Decision::TookBack, format!("{gone}{why}")),
    }
}
