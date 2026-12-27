pub mod challenger;
pub mod confirm;
pub mod curve;
pub mod cuts;
pub mod equal_text;
pub mod evidence;
pub mod examples;
pub mod fit;
pub mod in_time;
pub mod keep;
pub mod ledger;
pub mod measure;
pub mod methods;
pub mod part;
pub mod partition;
pub mod resample;
pub mod research;
pub mod shortlist;
pub mod standing;
pub mod sync;

#[cfg(test)]
mod cuts_tests_support;
#[cfg(test)]
pub mod test_data;

#[cfg(test)]
mod readings_tests;
#[cfg(test)]
mod refit_tests;

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::lesson_cache::selection_model::{Cuts, SelectionModel};
use challenger::{Challenger, Chosen, choose};
use curve::{Step, curve_of, trial};
use cuts::{CutCheck, choose_and_prove};
use equal_text::{EqualText, at_equal_text};
use examples::{Example, manifest};
use measure::Interval;
use methods::{Method, Reliability, compare, reliability};
use partition::{LeftOut, Parts, families, parts};
use standing::{Learnt, Retired, Standing, StandingCheck, worth_more_by};

const MIN_TRAIN_OF_EACH: usize = 50;
const MIN_TRAIN_FAMILIES: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Proven,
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
    pub calibration: Part,
    pub test: Part,
    pub left_out: LeftOut,
    pub of_each_wanted: usize,
    pub families_wanted: usize,
    pub challenger: Challenger,
    pub warm: CutCheck,
    pub cold: CutCheck,
    pub budgets: Vec<f64>,
    pub methods: Vec<Method>,
    pub on_unseen_lessons: Vec<Method>,
    pub reliability: Reliability,
    pub standing: Vec<StandingCheck>,
    pub worth_more: Option<WorthMore>,
    pub equal_text: EqualText,
    pub learning_curve: Vec<Step>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WorthMore {
    pub than_fit: i64,
    pub by: Option<Interval>,
}

impl WorthMore {
    fn is_sure(&self) -> bool {
        self.by.is_some_and(|by| by.low > 0.0)
    }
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
    pub calibration: Part,
    pub test: Part,
    pub left_out: LeftOut,
    pub of_each_wanted: usize,
    pub families_wanted: usize,
    pub standing: Vec<StandingCheck>,
    pub learning_curve: Vec<Step>,
}

impl TooLittle {
    pub fn retired(&self) -> Vec<Retired> {
        self.standing
            .iter()
            .filter_map(StandingCheck::retired)
            .collect()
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
    let enough = train.applied.min(train.beside) >= MIN_TRAIN_OF_EACH
        && train.families_where_known >= MIN_TRAIN_FAMILIES;
    if enough && !split.test.is_empty() {
        return Outcome::Fitted(Box::new(fitted(examples, split, standing, known_at)));
    }
    Outcome::TooLittle(Box::new(TooLittle {
        manifest: manifest(examples),
        train,
        calibration: Part::of(&split.calibration),
        test: Part::of(&split.test),
        left_out: split.left_out,
        of_each_wanted: MIN_TRAIN_OF_EACH,
        families_wanted: MIN_TRAIN_FAMILIES,
        standing: checked(standing, examples, &split.test),
        learning_curve: trial(&split),
    }))
}

pub fn faults(
    standing: &[Standing],
    examples: &[Example],
    known_at: DateTime<Utc>,
) -> Vec<Retired> {
    let newest = parts(examples, known_at).test;
    let checks = checked(standing, examples, &newest);
    checks.iter().filter_map(StandingCheck::retired).collect()
}

fn checked(standing: &[Standing], examples: &[Example], newest: &[Example]) -> Vec<StandingCheck> {
    standing
        .iter()
        .map(|one| StandingCheck::of(one, examples, newest))
        .collect()
}

fn fitted(
    examples: &[Example],
    split: Parts,
    standing: &[Standing],
    known_at: DateTime<Utc>,
) -> Refit {
    let on = (split.calibration.as_slice(), split.test.as_slice());
    let Chosen {
        model: bare,
        share,
        report: challenger,
    } = choose(fit::heads(&split.train), on);
    let (warm, cold) = (
        choose_and_prove(&bare, on, true),
        choose_and_prove(&bare, on, false),
    );
    let cuts = Cuts {
        warm: warm.proven(),
        cold: cold.proven(),
    };
    let model = SelectionModel { cuts, ..bare };
    let checks = checked(standing, examples, &split.test);
    let worth_more = standing
        .iter()
        .zip(&checks)
        .find(|(_, check)| check.fault().is_none())
        .map(|(one, check)| WorthMore {
            than_fit: check.fit_id,
            by: worth_more_by(&model, &one.fit, &split.test),
        });
    let equal_text = at_equal_text(&model, &split.test);
    let new = Candidate {
        model: &model,
        challenger: &challenger,
        slices: (&warm, &cold),
        equal_text: &equal_text,
    };
    let (decision, reason) = decide(&new, &checks, worth_more.as_ref());
    let taught: HashSet<i64> = split.train.iter().map(|row| row.lesson_id).collect();
    let unseen: Vec<Example> = split
        .test
        .iter()
        .filter(|row| !taught.contains(&row.lesson_id))
        .cloned()
        .collect();
    Refit {
        known_at,
        manifest: manifest(examples),
        decision,
        reason,
        retired: checks.iter().filter_map(StandingCheck::retired).collect(),
        learnt_from: Learnt::what(examples, &split.train),
        report: Report {
            train: Part::of(&split.train),
            calibration: Part::of(&split.calibration),
            test: Part::of(&split.test),
            left_out: split.left_out,
            of_each_wanted: MIN_TRAIN_OF_EACH,
            families_wanted: MIN_TRAIN_FAMILIES,
            challenger,
            warm,
            cold,
            budgets: methods::budgets(),
            methods: compare((&model, &share), &split.test),
            on_unseen_lessons: compare((&model, &share), &unseen),
            reliability: reliability(&model, &split.test),
            standing: checks,
            worth_more,
            equal_text,
            learning_curve: curve_of(&split, &model),
        },
        model,
    }
}

struct Candidate<'a> {
    model: &'a SelectionModel,
    challenger: &'a Challenger,
    slices: (&'a CutCheck, &'a CutCheck),
    equal_text: &'a EqualText,
}

impl Candidate<'_> {
    fn why_not_proven(&self) -> Option<String> {
        if self.challenger.loses_to_the_share() {
            return Some(
                "the fit on every input is not surely better than the share of each lesson on the newest weeks"
                    .to_owned(),
            );
        }
        let (warm, cold) = self.slices;
        if !self.model.cuts.decides() {
            return Some(format!(
                "nothing proven: warm hold {:?}, warm keep {:?}, cold hold {:?}, cold keep {:?}",
                warm.hold.proof, warm.keep.proof, cold.hold.proof, cold.keep.proof
            ));
        }
        self.equal_text.why_not_proven()
    }
}

fn decide(
    new: &Candidate<'_>,
    standing: &[StandingCheck],
    worth_more: Option<&WorthMore>,
) -> (Decision, String) {
    let not_better = worth_more
        .filter(|worth| !worth.is_sure())
        .map(|worth| format!("it is not surely worth more than fit {}", worth.than_fit));
    let fault = standing
        .first()
        .and_then(StandingCheck::retired)
        .map(|retired| format!("fit {} goes out: {}", retired.fit_id, retired.why));
    match (new.why_not_proven().or(not_better), fault) {
        (Some(why_not), Some(fault)) => (
            Decision::TookBack,
            format!("{fault}. The new fit does not replace it: {why_not}"),
        ),
        (Some(why_not), None) => (Decision::KeptWhatRuns, why_not),
        (None, fault) => {
            let better = worth_more.map_or_else(
                || "it proved what it decides on the newest weeks".to_owned(),
                |worth| format!("it is surely worth more than fit {}", worth.than_fit),
            );
            let also = fault.map(|fault| format!(". {fault}")).unwrap_or_default();
            (Decision::Proven, format!("{better}{also}"))
        }
    }
}
