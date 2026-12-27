use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::Serialize;

use super::examples::Example;
use super::fit::{chance, heads, logistic, loss};
use super::measure::{Dice, Interval};
use super::resample::{by_ranking, by_sums, ratio};
use crate::lesson_cache::selection_model::{Priors, SelectionModel};

const RESEARCH_ONLY: &str = "A small-sample study. It holds no model, nothing reads it, and no gate counts it. The intervals are 95%, drawn by session family.";
const OF_EACH_TO_LEARN: usize = 5;
const TOWARDS_THE_SHARE: f64 = 2.0;
const MATCH: [usize; 2] = [1, 3];
const SIZES: [usize; 5] = [10, 15, 20, 30, 40];
const FAMILIES_TO_TEST: usize = 10;
const DRAWS: usize = 40;
const CURVE_SEED: u64 = 0x0c0f_fee0_1e55_0a5e;
const SURE_AND_LIKELY_TO_SEE_IT: f64 = 1.96 + 0.84;

pub const METHODS: [&str; 5] = [
    "always the share that applied",
    "the share that applied for this lesson",
    "a fit on the match with the prompt",
    "the fit on every input",
    "the share of each lesson that mike would use",
];
type Chances = [f64; METHODS.len()];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Study {
    pub research_only: &'static str,
    pub cases: Cases,
    pub other_sessions_same_lessons: Vec<Score>,
    pub lessons_not_learnt_from: Vec<Score>,
    pub forward_in_time: Vec<Score>,
    pub curve: Vec<CurvePoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cases {
    pub cases: usize,
    pub families: usize,
    pub lessons: usize,
    pub applied: usize,
    pub lessons_that_showed_both: usize,
    pub share_of_the_three_largest_lessons: f64,
    pub match_known: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Score {
    pub method: &'static str,
    pub cases: usize,
    pub families: usize,
    pub ranks_right: Option<Interval>,
    pub loss: Interval,
    pub gain_over_the_share: Interval,
    pub families_to_be_sure_of_this_gain: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CurvePoint {
    pub families_learnt_from: usize,
    pub draws: usize,
    pub losses: Vec<Spread>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spread {
    pub method: &'static str,
    pub median: f64,
    pub one_in_ten_below: f64,
    pub one_in_ten_above: f64,
    pub draws_better_than_the_share: f64,
}

struct Judged {
    family: i64,
    applied: bool,
    chances: Chances,
}

pub fn study(examples: &[Example]) -> Study {
    let rows: Vec<Example> = examples
        .iter()
        .filter(|row| row.said.applied.is_some() && !row.only_trains)
        .cloned()
        .collect();
    let apart = |row: &Example, of: &Example| row.family_id != of.family_id;
    Study {
        research_only: RESEARCH_ONLY,
        cases: cases(&rows),
        other_sessions_same_lessons: scores(&judged(&rows, apart)),
        lessons_not_learnt_from: scores(&judged(&rows, |row, of| {
            apart(row, of) && row.lesson_id != of.lesson_id
        })),
        forward_in_time: scores(&judged(&rows, |row, of| {
            apart(row, of) && row.available_at <= of.supplied_at
        })),
        curve: curve(&rows),
    }
}

fn cases(rows: &[Example]) -> Cases {
    let mut by_lesson: BTreeMap<i64, (usize, usize)> = BTreeMap::new();
    for row in rows {
        let (applied, all) = by_lesson.entry(row.lesson_id).or_default();
        *applied += usize::from(row.applied());
        *all += 1;
    }
    let mut sizes: Vec<usize> = by_lesson.values().map(|(_, all)| *all).collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    let largest: usize = sizes.iter().take(3).sum();
    Cases {
        cases: rows.len(),
        families: families(rows).len(),
        lessons: by_lesson.len(),
        applied: rows.iter().filter(|row| row.applied()).count(),
        lessons_that_showed_both: by_lesson
            .values()
            .filter(|(applied, all)| *applied > 0 && applied < all)
            .count(),
        share_of_the_three_largest_lessons: largest as f64 / rows.len().max(1) as f64,
        match_known: rows
            .iter()
            .filter(|row| row.inputs.prompt_match.is_some())
            .count(),
    }
}

fn families(rows: &[Example]) -> Vec<i64> {
    let families: BTreeSet<i64> = rows.iter().map(|row| row.family_id).collect();
    families.into_iter().collect()
}

fn judged(rows: &[Example], learns: impl Fn(&Example, &Example) -> bool) -> Vec<Judged> {
    rows.iter()
        .filter_map(|of| {
            let train: Vec<Example> = rows.iter().filter(|row| learns(row, of)).cloned().collect();
            Some(Judged {
                family: of.family_id,
                applied: of.applied(),
                chances: Learnt::from(&train)?.chances(of),
            })
        })
        .collect()
}

struct Learnt<'a> {
    train: &'a [Example],
    share: f64,
    priors: Priors,
    by_match: Vec<f64>,
    by_all: Vec<f64>,
}

impl<'a> Learnt<'a> {
    fn from(train: &'a [Example]) -> Option<Self> {
        let applied = train.iter().filter(|row| row.applied()).count();
        if applied.min(train.len() - applied) < OF_EACH_TO_LEARN {
            return None;
        }
        let heads = heads(train);
        let on_the_match: Vec<_> = train
            .iter()
            .map(|row| {
                (
                    only_the_match(row.inputs.values(&heads.priors)),
                    row.applied(),
                )
            })
            .collect();
        Some(Self {
            train,
            share: applied as f64 / train.len() as f64,
            by_match: logistic(&on_the_match).to_vec(),
            by_all: heads.applicable,
            priors: heads.priors,
        })
    }

    fn chances(&self, of: &Example) -> Chances {
        let same = || {
            self.train
                .iter()
                .filter(|row| row.lesson_id == of.lesson_id)
        };
        let applied = same().filter(|row| row.applied()).count() as f64;
        let for_lesson = (applied + TOWARDS_THE_SHARE * self.share)
            / (same().count() as f64 + TOWARDS_THE_SHARE);
        let values = of.inputs.values(&self.priors);
        [
            self.share,
            for_lesson,
            chance(&self.by_match, &only_the_match(values)),
            chance(&self.by_all, &values),
            SelectionModel::share_of_each_lesson(None, self.priors)
                .chances(&of.inputs)
                .applicable,
        ]
    }
}

fn only_the_match<const N: usize>(mut values: [f64; N]) -> [f64; N] {
    for (at, value) in values.iter_mut().enumerate().skip(1) {
        if !MATCH.contains(&at) {
            *value = 0.0;
        }
    }
    values
}

fn mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let (sum, count) = values.fold((0.0, 0_usize), |(sum, n), value| (sum + value, n + 1));
    (count > 0).then(|| sum / count as f64)
}

const HOW_MANY: usize = METHODS.len();

fn mean_loss<'a>(rows: impl IntoIterator<Item = &'a Judged>, method: usize) -> Option<f64> {
    mean(
        rows.into_iter()
            .map(|row| loss(row.chances[method], row.applied)),
    )
}

fn gain(rows: &[&Judged], method: usize) -> Option<f64> {
    let lost = |method| mean_loss(rows.iter().copied(), method);
    Some(lost(0)? - lost(method)?)
}

fn scores(rows: &[Judged]) -> Vec<Score> {
    let family = |row: &Judged| row.family;
    let count = rows.iter().map(family).collect::<HashSet<_>>().len();
    let ranks_right: [Option<Interval>; HOW_MANY] =
        by_ranking(rows, family, |row| (row.chances, row.applied), |each| *each);
    let lost = by_sums(
        rows,
        family,
        |row| {
            let mut parts = [1.0; HOW_MANY + 1];
            for (part, chance) in parts.iter_mut().zip(row.chances) {
                *part = loss(chance, row.applied);
            }
            parts
        },
        |sums| -> [Option<f64>; 2 * HOW_MANY] {
            let mean = |method: usize| ratio(sums[method], sums[HOW_MANY]);
            std::array::from_fn(|at| {
                let lost = mean(at % HOW_MANY)?;
                if at < HOW_MANY {
                    Some(lost)
                } else {
                    Some(mean(0)? - lost)
                }
            })
        },
    );
    METHODS
        .iter()
        .enumerate()
        .filter_map(|(at, method)| {
            let gained = lost[HOW_MANY + at]?;
            Some(Score {
                method,
                cases: rows.len(),
                families: count,
                ranks_right: ranks_right[at].filter(|_| at > 0),
                loss: lost[at]?,
                gain_over_the_share: gained,
                families_to_be_sure_of_this_gain: (gained.value > 0.0)
                    .then(|| families_to_be_sure(rows, at))
                    .flatten(),
            })
        })
        .collect()
}

fn families_to_be_sure(rows: &[Judged], method: usize) -> Option<usize> {
    let mut by_family: BTreeMap<i64, Vec<&Judged>> = BTreeMap::new();
    for row in rows {
        by_family.entry(row.family).or_default().push(row);
    }
    let gains: Vec<f64> = by_family
        .values()
        .filter_map(|rows| gain(rows, method))
        .collect();
    let middle = mean(gains.iter().copied()).filter(|middle| *middle > 0.0)?;
    let spread = mean(gains.iter().map(|gain| (gain - middle).powi(2)))?.sqrt();
    Some((SURE_AND_LIKELY_TO_SEE_IT * spread / middle).powi(2).ceil() as usize)
}

fn curve(rows: &[Example]) -> Vec<CurvePoint> {
    let families = families(rows);
    SIZES
        .into_iter()
        .filter(|size| families.len() >= size + FAMILIES_TO_TEST)
        .filter_map(|size| point(rows, &families, size))
        .collect()
}

fn point(rows: &[Example], families: &[i64], size: usize) -> Option<CurvePoint> {
    let drawn: Vec<Chances> = (0..DRAWS)
        .filter_map(|draw| {
            let mut order = families.to_vec();
            Dice::new(CURVE_SEED ^ ((size as u64) << 32) ^ draw as u64).shuffle(&mut order);
            let learnt: HashSet<i64> = order.into_iter().take(size).collect();
            losses(rows, &learnt)
        })
        .collect();
    (!drawn.is_empty()).then(|| CurvePoint {
        families_learnt_from: size,
        draws: drawn.len(),
        losses: METHODS
            .iter()
            .enumerate()
            .map(|(at, method)| spread(method, at, &drawn))
            .collect(),
    })
}

fn losses(rows: &[Example], learnt: &HashSet<i64>) -> Option<Chances> {
    let (train, test): (Vec<Example>, Vec<Example>) = rows
        .iter()
        .cloned()
        .partition(|row| learnt.contains(&row.family_id));
    let learnt = Learnt::from(&train)?;
    let judged: Vec<Judged> = test
        .iter()
        .map(|of| Judged {
            family: of.family_id,
            applied: of.applied(),
            chances: learnt.chances(of),
        })
        .collect();
    let mut found = [0.0; METHODS.len()];
    for (at, slot) in found.iter_mut().enumerate() {
        *slot = mean_loss(&judged, at)?;
    }
    Some(found)
}

fn spread(method: &'static str, at: usize, drawn: &[Chances]) -> Spread {
    let mut losses: Vec<f64> = drawn.iter().map(|losses| losses[at]).collect();
    losses.sort_by(f64::total_cmp);
    let part = |share: f64| {
        let place = (share * (losses.len().max(1) - 1) as f64).round() as usize;
        losses.get(place).copied().unwrap_or_default()
    };
    let better = drawn.iter().filter(|losses| losses[at] < losses[0]).count();
    Spread {
        method,
        median: part(0.5),
        one_in_ten_below: part(0.1),
        one_in_ten_above: part(0.9),
        draws_better_than_the_share: better as f64 / drawn.len().max(1) as f64,
    }
}

#[cfg(test)]
#[path = "research_tests.rs"]
mod tests;
