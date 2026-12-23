use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::{Value, json};

use super::compared::places_of_each_text;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, noul};
use crate::store::persistence::improvement::repeats::PushbackPrompt;
use crate::store::persistence::improvement::repeats_kept::{AskedQuestion, PairAnswer};

pub(super) const POINT: &str = "repeats_group";
pub(super) const QUESTION_SET: &str = "repeats_group_v2";
pub(super) const MIN_SAME: f64 = 0.8;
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

fn question_key(n: usize) -> String {
    format!("pair_{n}")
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

fn question(n: usize) -> Question {
    noul(
        &format!("Is message B of pair {n} the same request as message A, restated?"),
        "both messages ask for the same thing, in different words or after a first attempt failed",
        "the messages ask for different things, even if they share a topic",
    )
}

pub(super) fn questions(count: usize) -> BTreeMap<String, Question> {
    (0..count).map(|n| (question_key(n), question(n))).collect()
}

pub(super) fn asked_question() -> AskedQuestion {
    AskedQuestion {
        set: QUESTION_SET,
        wording: json!(question(0)),
    }
}

pub(super) fn state(group: &[(&PushbackPrompt, &PushbackPrompt)]) -> Value {
    json!({
        "pairs": group
            .iter()
            .enumerate()
            .map(|(n, (a, b))| json!({ "pair": n, "message_a": a.asked, "message_b": b.asked }))
            .collect::<Vec<_>>(),
    })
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
        .map(|p| if *p >= MIN_SAME { *p } else { 1.0 - *p })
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
        let (yes, no): (Vec<_>, Vec<_>) = self
            .at_their_places(kept)
            .into_iter()
            .partition(|(.., same)| *same >= MIN_SAME);
        set_all(sim, &yes, 1.0);
        set_all(sim, &no, 0.0);
        let brought: Vec<(usize, usize)> = yes
            .iter()
            .flat_map(|&(i, j, _)| [(i, j), (j, i)])
            .flat_map(|(from, to)| grouped_with(&sim[from], threshold).map(move |x| (x, to)))
            .filter(|(x, to)| x != to)
            .collect();
        for (i, j) in brought {
            set_both(sim, i, j, 1.0);
        }
        set_all(sim, &no, 0.0);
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
