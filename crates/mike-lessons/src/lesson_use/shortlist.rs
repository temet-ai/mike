use std::cmp::Ordering;
use std::collections::HashMap;

use super::examples::Example;

pub fn by_prompt<'a>(rows: impl IntoIterator<Item = &'a Example>) -> Vec<Vec<&'a Example>> {
    let mut place: HashMap<(i64, i64), usize> = HashMap::new();
    let mut prompts: Vec<Vec<&Example>> = Vec::new();
    for row in rows {
        let at = *place.entry(row.prompt()).or_insert(prompts.len());
        if at == prompts.len() {
            prompts.push(Vec::new());
        }
        if let Some(prompt) = prompts.get_mut(at) {
            prompt.push(row);
        }
    }
    prompts
}

fn best_first(a: Option<f64>, b: Option<f64>) -> Ordering {
    let of = |score: Option<f64>| score.unwrap_or(f64::NEG_INFINITY);
    of(b).total_cmp(&of(a))
}

pub fn in_the_callers_order<'a>(prompt: &[&'a Example]) -> Vec<&'a Example> {
    let mut order = prompt.to_vec();
    order.sort_by(|a, b| {
        best_first(a.place.by_situation, b.place.by_situation)
            .then_with(|| best_first(a.place.by_match, b.place.by_match))
            .then_with(|| a.lesson_id.cmp(&b.lesson_id))
            .then_with(|| a.item_id.cmp(&b.item_id))
    });
    order
}

pub fn whole_within(room: u64, in_order: &[(bool, u64)]) -> Vec<bool> {
    let mut left = room;
    in_order
        .iter()
        .map(|(is_wanted, chars)| {
            let fits = *is_wanted && *chars <= left;
            if fits {
                left -= chars;
            }
            fits
        })
        .collect()
}

pub fn text_of(row: &Example, weight: f64) -> f64 {
    weight * row.chars() as f64
}

pub fn within(room: f64, best_first: &[(f64, f64)]) -> Vec<f64> {
    let mut left = room;
    best_first
        .iter()
        .map(|(wanted, text)| {
            let share = if *text > 0.0 {
                wanted.min(left / text).max(0.0)
            } else {
                *wanted
            };
            left -= share * text;
            share
        })
        .collect()
}

#[cfg(test)]
#[path = "shortlist_tests.rs"]
mod tests;
