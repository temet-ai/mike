use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::compared::Compared;
use super::group::star_groups;
use super::pairs::{Answers, Pair, text_pair};
use crate::store::persistence::improvement::repeats::{AskKind, PushbackPrompt};

const FLOOR: f32 = 0.5;
const TRIES: usize = 2;
const TRIES_AFTER_AGAIN: usize = 4;
const TRIES_WITHIN_A_KIND: usize = 3;
const LONG_WORD: usize = 5;

#[derive(Debug, Clone, Copy)]
struct Place {
    seed: usize,
    size: usize,
}

pub(super) struct Field<'a> {
    kept: &'a [PushbackPrompt],
    cosine: &'a [Vec<f32>],
    judged: Vec<Vec<f32>>,
    threshold: f32,
    words_of_goes: HashMap<usize, HashSet<&'a str>>,
}

impl<'a> Field<'a> {
    pub(super) fn of(compared: &'a Compared, answers: &Answers, threshold: f32) -> Self {
        let mut judged = compared.sim.clone();
        answers.write_into(&compared.kept, &mut judged, threshold);
        Self {
            kept: &compared.kept,
            cosine: &compared.sim,
            judged,
            threshold,
            words_of_goes: words_of_goes(&compared.kept),
        }
    }

    pub(super) fn next_pairs(&self, answers: &Answers) -> Vec<Pair> {
        let places = self.places();
        let mut found: Vec<Pair> = places
            .iter()
            .filter_map(|place| {
                self.nearest(*place, &places)
                    .into_iter()
                    .map(|other| self.pair(place.seed, other.seed))
                    .find(|pair| !answers.know(self.text(pair.i), self.text(pair.j)))
            })
            .collect();
        found.sort_by(|a, b| {
            self.turn(a)
                .cmp(&self.turn(b))
                .then(b.cosine.total_cmp(&a.cosine))
                .then((a.i, a.j).cmp(&(b.i, b.j)))
        });
        let mut seen = HashSet::new();
        found.retain(|pair| seen.insert(text_pair(self.text(pair.i), self.text(pair.j))));
        found
    }

    fn places(&self) -> Vec<Place> {
        let groups = star_groups(&self.judged, self.threshold);
        let in_a_group: HashSet<usize> = groups.iter().flatten().copied().collect();
        let alone = (0..self.kept.len()).filter(|at| !in_a_group.contains(at));
        groups
            .iter()
            .map(|members| Place {
                seed: members[0],
                size: members.len(),
            })
            .chain(alone.map(|seed| Place { seed, size: 1 }))
            .collect()
    }

    fn nearest(&self, place: Place, places: &[Place]) -> Vec<Place> {
        let others = places
            .iter()
            .filter(|other| self.text(other.seed) != self.text(place.seed));
        if let Some(kind) = self.kind(place.seed).filter(|kind| kind.is_one_ask()) {
            let of_the_kind = others.filter(|other| self.kind(other.seed) == Some(kind));
            return self.within_a_kind(place, of_the_kind.copied().collect());
        }
        let tries = match self.kind(place.seed) {
            Some(AskKind::Again) => TRIES_AFTER_AGAIN,
            _ => TRIES,
        };
        let row = &self.cosine[place.seed];
        let mut near: Vec<Place> = others
            .filter(|other| row[other.seed] >= FLOOR)
            .copied()
            .collect();
        near.sort_by(|a, b| {
            row[b.seed]
                .total_cmp(&row[a.seed])
                .then(a.seed.cmp(&b.seed))
        });
        near.truncate(tries);
        near
    }

    fn within_a_kind(&self, place: Place, others: Vec<Place>) -> Vec<Place> {
        let mut alike: Vec<(f32, Place)> = others
            .into_iter()
            .map(|other| (self.likeness(place.seed, other.seed), other))
            .collect();
        alike.sort_by(|(a, first), (b, second)| {
            b.total_cmp(a)
                .then((second.size, second.seed).cmp(&(first.size, first.seed)))
        });
        let mut others: Vec<Place> = alike.into_iter().map(|(_, other)| other).collect();
        let biggest = (0..others.len())
            .filter(|&at| others[at].size > 1)
            .max_by_key(|&at| (others[at].size, Reverse(at)));
        if let Some(at) = biggest {
            others[..=at].rotate_right(1);
        }
        others.truncate(TRIES_WITHIN_A_KIND);
        others
    }

    fn likeness(&self, a: usize, b: usize) -> f32 {
        match (self.words_of_goes.get(&a), self.words_of_goes.get(&b)) {
            (Some(a), Some(b)) => a.intersection(b).count() as f32,
            _ => self.cosine[a][b],
        }
    }

    fn pair(&self, a: usize, b: usize) -> Pair {
        Pair {
            i: a.min(b),
            j: a.max(b),
            cosine: self.cosine[a][b],
        }
    }

    fn turn(&self, pair: &Pair) -> u8 {
        let either = |wanted: fn(AskKind) -> bool| {
            [pair.i, pair.j]
                .into_iter()
                .filter_map(|at| self.kind(at))
                .any(wanted)
        };
        if either(AskKind::is_one_ask) {
            0
        } else {
            u8::from(!either(|kind| kind == AskKind::Again)) + 1
        }
    }

    fn kind(&self, at: usize) -> Option<AskKind> {
        self.kept[at].kind
    }

    fn text(&self, at: usize) -> &str {
        &self.kept[at].asked
    }
}

fn words_of_goes(kept: &[PushbackPrompt]) -> HashMap<usize, HashSet<&str>> {
    kept.iter()
        .enumerate()
        .filter(|(_, prompt)| prompt.kind == Some(AskKind::Go))
        .map(|(at, prompt)| {
            let words = prompt
                .said_before
                .iter()
                .flat_map(|ending| ending.split(|c: char| !c.is_alphanumeric()))
                .filter(|word| word.len() >= LONG_WORD)
                .collect();
            (at, words)
        })
        .collect()
}

#[cfg(test)]
#[path = "choose_tests.rs"]
mod tests;
