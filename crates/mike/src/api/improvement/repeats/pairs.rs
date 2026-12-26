use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::compared::places_of_each_text;
use super::group::APART;
use crate::llm::decisions::point::Asked;
use crate::repeated_asks::{QUESTION_SET, is_same, question, question_key, state_of_texts};
use crate::store::persistence::improvement::repeats::PushbackPrompt;
use crate::store::persistence::improvement::repeats_kept::{AskedQuestion, PairAnswer};

const BAND_BELOW: f32 = 0.10;
const BAND_ABOVE: f32 = 0.05;
pub(super) const GROUP: usize = 5;
const CLOSEST: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pair {
    pub i: usize,
    pub j: usize,
    pub cosine: f32,
}

pub(super) fn borderline(sim: &[Vec<f32>], threshold: f32) -> Vec<Pair> {
    let mut pairs = Vec::new();
    for (i, row) in sim.iter().enumerate() {
        for (j, cosine) in row.iter().enumerate().skip(i + 1) {
            if *cosine >= threshold - BAND_BELOW && *cosine <= threshold + BAND_ABOVE {
                pairs.push(Pair {
                    i,
                    j,
                    cosine: *cosine,
                });
            }
        }
    }
    pairs.sort_by(|a, b| {
        (a.cosine - threshold)
            .abs()
            .total_cmp(&(b.cosine - threshold).abs())
            .then(a.i.cmp(&b.i))
            .then(a.j.cmp(&b.j))
    });
    pairs
}

pub(super) fn within_reach(cosine: f32, threshold: f32) -> bool {
    cosine >= threshold - BAND_BELOW
}

pub(super) fn asked_question(answered_by: &str) -> AskedQuestion {
    AskedQuestion {
        set: QUESTION_SET,
        wording: json!({ "question": question(0), "answered_by": answered_by }),
    }
}

pub(super) fn state(group: &[(&PushbackPrompt, &PushbackPrompt)]) -> Value {
    let texts: Vec<(&str, &str)> = group
        .iter()
        .map(|(a, b)| (a.asked.as_str(), b.asked.as_str()))
        .collect();
    state_of_texts(&texts)
}

pub(super) fn compose(asked: &Asked, count: usize) -> Option<Vec<Option<f64>>> {
    if asked.error.is_some() || asked.answers.is_empty() {
        return None;
    }
    Some((0..count).map(|n| asked.noul(&question_key(n))).collect())
}

pub(super) fn applied_score(answers: &[Option<f64>]) -> f64 {
    let sure: Vec<f64> = answers
        .iter()
        .flatten()
        .map(|p| if is_same(*p) { *p } else { 1.0 - *p })
        .collect();
    if sure.is_empty() {
        return 0.0;
    }
    sure.iter().sum::<f64>() / sure.len() as f64
}

pub(super) fn text_pair(a: &str, b: &str) -> (String, String) {
    let (first, second) = if a <= b { (a, b) } else { (b, a) };
    (first.to_owned(), second.to_owned())
}

#[derive(Debug, Default)]
pub(super) struct Answers(HashMap<(String, String), Option<f64>>);

impl Answers {
    pub(super) fn of(kept: Vec<PairAnswer>) -> Self {
        let mut answers = Self::default();
        for answer in kept {
            answers.add(&answer.text_a, &answer.text_b, answer.same);
        }
        answers
    }

    pub(super) fn add(&mut self, a: &str, b: &str, same: Option<f64>) {
        self.0.insert(text_pair(a, b), same);
    }

    pub(super) fn know(&self, a: &str, b: &str) -> bool {
        self.0.contains_key(&text_pair(a, b))
    }

    pub(super) fn unanswered(&self, kept: &[PushbackPrompt], closest: Vec<Pair>) -> Vec<Pair> {
        let mut seen = HashSet::new();
        closest
            .into_iter()
            .map(|pair| (text_pair(&kept[pair.i].asked, &kept[pair.j].asked), pair))
            .filter(|(texts, _)| seen.insert(texts.clone()))
            .take(CLOSEST)
            .filter(|(texts, _)| !self.0.contains_key(texts))
            .map(|(_, pair)| pair)
            .collect()
    }

    pub(super) fn write_into(&self, kept: &[PushbackPrompt], sim: &mut [Vec<f32>], threshold: f32) {
        let told_apart = apart_in(sim);
        let (yes, no): (Vec<_>, Vec<_>) = self
            .at_their_places(kept)
            .into_iter()
            .partition(|(.., same)| is_same(*same));
        set_all(sim, &yes, 1.0);
        set_all(sim, &no, APART);
        let brought: Vec<(usize, usize)> = yes
            .iter()
            .flat_map(|&(i, j, _)| [(i, j), (j, i)])
            .flat_map(|(from, to)| grouped_with(&sim[from], threshold).map(move |x| (x, to)))
            .filter(|(x, to)| x != to)
            .collect();
        for (i, j) in brought {
            set_both(sim, i, j, 1.0);
        }
        set_all(sim, &no, APART);
        for (i, j) in told_apart {
            set_both(sim, i, j, APART);
        }
    }

    fn at_their_places(&self, kept: &[PushbackPrompt]) -> Vec<(usize, usize, f64)> {
        let places = places_of_each_text(kept);
        let of = |text: &str| places.get(text).cloned().unwrap_or_default();
        self.0
            .iter()
            .filter_map(|((a, b), same)| Some((of(a), of(b), (*same)?)))
            .flat_map(|(at_a, at_b, same)| {
                at_a.into_iter()
                    .flat_map(move |i| at_b.clone().into_iter().map(move |j| (i, j, same)))
            })
            .collect()
    }
}

fn apart_in(sim: &[Vec<f32>]) -> Vec<(usize, usize)> {
    sim.iter()
        .enumerate()
        .flat_map(|(i, row)| {
            row.iter()
                .enumerate()
                .skip(i + 1)
                .filter(|(_, cosine)| **cosine <= APART)
                .map(move |(j, _)| (i, j))
        })
        .collect()
}

fn grouped_with(row: &[f32], threshold: f32) -> impl Iterator<Item = usize> {
    row.iter()
        .enumerate()
        .filter(move |(_, cosine)| **cosine >= threshold)
        .map(|(at, _)| at)
}

fn set_all(sim: &mut [Vec<f32>], pairs: &[(usize, usize, f64)], value: f32) {
    for &(i, j, _) in pairs {
        set_both(sim, i, j, value);
    }
}

fn set_both(sim: &mut [Vec<f32>], i: usize, j: usize, value: f32) {
    sim[i][j] = value;
    sim[j][i] = value;
}

#[cfg(test)]
#[path = "pairs_tests.rs"]
mod tests;
