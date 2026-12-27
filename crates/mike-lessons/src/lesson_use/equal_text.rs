use std::collections::HashSet;

use serde::Serialize;

use super::cuts::{USE_KNOWN, USED};
use super::examples::Example;
use super::measure::Interval;
use super::resample::{by_sums, ratio};
use super::shortlist::{by_prompt, in_the_callers_order, text_of, whole_within, within};
use crate::lesson_cache::SelectionCall;
use crate::lesson_cache::selection_model::SelectionModel;

const FAMILIES_WITH_A_USE: usize = 30;
const PER_CHARACTERS: f64 = 1_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EqualText {
    pub prompts: usize,
    pub cases: usize,
    pub use_not_known: usize,
    pub used_families: usize,
    pub used_families_wanted: usize,
    pub uses_as_sent: Option<f64>,
    pub uses_with_this: Option<f64>,
    pub gained: Option<Interval>,
    pub estimate_with_parts_of_lessons: Option<Interval>,
}

fn was_sent(row: &Example) -> f64 {
    f64::from(u8::from(row.was_chosen()))
}

fn would_be_sent(model: &SelectionModel, row: &Example) -> f64 {
    match model.judge(&row.inputs).1 {
        SelectionCall::Keep => 1.0,
        SelectionCall::Hold => 0.0,
        SelectionCall::Ask => was_sent(row),
    }
}

struct Sent {
    family: i64,
    uses: f64,
    text: f64,
    as_sent: f64,
    with_this: f64,
    by_parts: f64,
}

fn whole_lessons(prompt: &[&Example], model: &SelectionModel) -> HashSet<i64> {
    let order = in_the_callers_order(prompt);
    let sent = order.iter().filter(|row| row.was_chosen());
    let room = sent.map(|row| row.chars()).sum();
    let wanted: Vec<(bool, u64)> = order
        .iter()
        .map(|row| (would_be_sent(model, row) > 0.0, row.chars()))
        .collect();
    let fits = order.iter().zip(whole_within(room, &wanted));
    fits.filter(|(_, fits)| *fits)
        .map(|(row, _)| row.item_id)
        .collect()
}

fn sent_in(prompt: &[&Example], model: &SelectionModel) -> Vec<Sent> {
    let whole = whole_lessons(prompt, model);
    let chance = |row: &Example| model.chances(&row.inputs).worth();
    let mut order = prompt.to_vec();
    order.sort_by(|a, b| chance(b).total_cmp(&chance(a)));
    let text = |row: &Example| text_of(row, row.weight_of_use());
    let room = order.iter().map(|row| was_sent(row) * text(row)).sum();
    let wanted: Vec<(f64, f64)> = order
        .iter()
        .map(|row| (would_be_sent(model, row), text(row)))
        .collect();
    let parts = within(room, &wanted);
    let known = order.iter().zip(parts).filter(|(row, _)| USE_KNOWN(row));
    known
        .map(|(row, by_parts)| Sent {
            family: row.family_id,
            uses: row.weight_of_use() * f64::from(u8::from(USED(row))),
            text: text(row),
            as_sent: was_sent(row),
            with_this: f64::from(u8::from(whole.contains(&row.item_id))),
            by_parts,
        })
        .collect()
}

fn uses_per_text(uses: f64, characters: f64) -> Option<f64> {
    ratio(PER_CHARACTERS * uses, characters)
}

pub fn at_equal_text(model: &SelectionModel, rows: &[Example]) -> EqualText {
    let there = rows.iter().filter(|row| row.reached_the_session());
    let prompts = by_prompt(there.clone());
    let sent: Vec<Sent> = prompts
        .iter()
        .flat_map(|prompt| sent_in(prompt, model))
        .collect();
    let used: HashSet<i64> = rows
        .iter()
        .filter(|row| USED(row))
        .map(|row| row.family_id)
        .collect();
    let [as_sent, with_this, gained, gained_by_parts] = by_sums(
        &sent,
        |one| one.family,
        |one| {
            let of = |share: f64| (one.uses * share, one.text * share);
            let (before, whole, parts) = (of(one.as_sent), of(one.with_this), of(one.by_parts));
            [before.0, before.1, whole.0, whole.1, parts.0, parts.1]
        },
        |[uses, text, whole_uses, whole_text, part_uses, part_text]| {
            let before = uses_per_text(*uses, *text);
            let whole = uses_per_text(*whole_uses, *whole_text);
            let parts = uses_per_text(*part_uses, *part_text);
            let gained =
                |after: Option<f64>| before.zip(after).map(|(before, after)| after - before);
            [before, whole, gained(whole), gained(parts)]
        },
    );
    EqualText {
        prompts: prompts.len(),
        cases: sent.len(),
        use_not_known: there.count() - sent.len(),
        used_families: used.len(),
        used_families_wanted: FAMILIES_WITH_A_USE,
        uses_as_sent: as_sent.map(|sent| sent.value),
        uses_with_this: with_this.map(|this| this.value),
        gained,
        estimate_with_parts_of_lessons: gained_by_parts,
    }
}

impl EqualText {
    pub fn why_not_proven(&self) -> Option<String> {
        if self.used_families < self.used_families_wanted {
            return Some(format!(
                "too little is known of its use: lessons were used in {} session families of the newest weeks, {} are needed",
                self.used_families, self.used_families_wanted
            ));
        }
        let is_sure = |gain: Option<Interval>| gain.is_some_and(|gain| gain.low > 0.0);
        if is_sure(self.gained) {
            return None;
        }
        let why = if is_sure(self.estimate_with_parts_of_lessons) {
            "it gives more used lessons for the same text only when parts of lessons are counted, and no prompt can hold those"
        } else {
            "it does not surely give more used lessons for the same text than what was sent"
        };
        Some(why.to_owned())
    }
}

#[cfg(test)]
#[path = "equal_text_tests.rs"]
mod tests;
