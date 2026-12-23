pub mod bands;
pub mod fit;
pub mod history;

#[cfg(test)]
mod refit_tests;

use serde::Serialize;

use crate::lesson_cache::{UseCalibration, UseWeights};
use bands::{AtFloor, Bands};
use fit::{fit, log_loss};
use history::{JudgedSupply, Labelled, labelled};

const HISTORY_DAYS: i64 = 45;
const HELD_OUT_ONE_IN: usize = 5;
const MIN_USED_TO_FIT: usize = 50;
const MIN_USED_HELD_OUT: usize = 15;
const KEEP_USED: f64 = 0.92;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Refit {
    pub adopted: bool,
    pub weights: UseWeights,
    pub floor: f64,
    pub train_rows: usize,
    pub held_out_rows: usize,
    pub held_out_log_loss: f64,
    pub in_force_log_loss: f64,
    pub bands: Bands,
    pub at_floor: AtFloor,
}

pub fn refit(judged: &[JudgedSupply], in_force: &UseCalibration) -> Option<Refit> {
    let rows = recent(labelled(judged));
    let (train, held_out) = rows.split_at(rows.len() - rows.len() / HELD_OUT_ONE_IN);
    if used_in(train) < MIN_USED_TO_FIT || used_in(held_out) < MIN_USED_HELD_OUT {
        return None;
    }
    let weights = fit(&UseWeights::BUILT_IN, train);
    let held_out_log_loss = log_loss(&weights, held_out);
    let in_force_log_loss = log_loss(&in_force.weights, held_out);
    let floor = match in_force.id {
        Some(_) => in_force.floor,
        None => bands::floor_keeping(KEEP_USED, &weights, held_out),
    };
    Some(Refit {
        adopted: held_out_log_loss <= in_force_log_loss,
        weights,
        floor,
        train_rows: train.len(),
        held_out_rows: held_out.len(),
        held_out_log_loss,
        in_force_log_loss,
        bands: Bands::of(&weights, held_out),
        at_floor: AtFloor::of(&weights, floor, held_out),
    })
}

fn recent(mut rows: Vec<Labelled>) -> Vec<Labelled> {
    if let Some(newest) = rows.last().map(|row| row.supplied_at) {
        let from = newest - chrono::Duration::days(HISTORY_DAYS);
        rows.retain(|row| row.supplied_at >= from);
    }
    rows
}

fn used_in(rows: &[Labelled]) -> usize {
    rows.iter().filter(|row| row.used).count()
}
