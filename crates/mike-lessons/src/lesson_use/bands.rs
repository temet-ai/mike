use serde::{Deserialize, Serialize};

use super::history::Labelled;
use crate::lesson_cache::UseWeights;

const BANDS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub from: f64,
    pub to: f64,
    pub used: usize,
    pub judged: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bands {
    pub probability: Vec<Band>,
    pub probability_not_jev: Vec<Band>,
    pub score: Vec<Band>,
}

impl Bands {
    pub fn of(weights: &UseWeights, held_out: &[Labelled]) -> Self {
        let likely = |row: &&Labelled| (weights.probability(&row.inputs), row.used);
        Self {
            probability: fifths(held_out.iter().map(|row| likely(&row)).collect()),
            probability_not_jev: fifths(
                held_out
                    .iter()
                    .filter(|row| !row.by_jev)
                    .map(|row| likely(&row))
                    .collect(),
            ),
            score: fifths(
                held_out
                    .iter()
                    .map(|row| (row.inputs.score, row.used))
                    .collect(),
            ),
        }
    }
}

fn fifths(mut rows: Vec<(f64, bool)>) -> Vec<Band> {
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    (0..BANDS)
        .filter_map(|band| {
            let rows = rows.get(rows.len() * band / BANDS..rows.len() * (band + 1) / BANDS)?;
            Some(Band {
                from: rows.first()?.0,
                to: rows.last()?.0,
                used: rows.iter().filter(|(_, used)| *used).count(),
                judged: rows.len(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtFloor {
    pub judged: usize,
    pub used: usize,
    pub not_applicable: usize,
    pub passed_judged: usize,
    pub passed_used: usize,
    pub passed_not_applicable: usize,
}

impl AtFloor {
    pub fn of(weights: &UseWeights, floor: f64, held_out: &[Labelled]) -> Self {
        let passed: Vec<&Labelled> = held_out
            .iter()
            .filter(|row| weights.probability(&row.inputs) >= floor)
            .collect();
        Self {
            judged: held_out.len(),
            used: held_out.iter().filter(|row| row.used).count(),
            not_applicable: held_out.iter().filter(|row| !row.applicable).count(),
            passed_judged: passed.len(),
            passed_used: passed.iter().filter(|row| row.used).count(),
            passed_not_applicable: passed.iter().filter(|row| !row.applicable).count(),
        }
    }
}

pub fn floor_keeping(share: f64, weights: &UseWeights, held_out: &[Labelled]) -> f64 {
    let mut used: Vec<f64> = held_out
        .iter()
        .filter(|row| row.used)
        .map(|row| weights.probability(&row.inputs))
        .collect();
    used.sort_by(f64::total_cmp);
    let dropped = ((1.0 - share) * used.len() as f64).floor() as usize;
    used.get(dropped)
        .copied()
        .unwrap_or(f64::from(f32::EPSILON))
}
