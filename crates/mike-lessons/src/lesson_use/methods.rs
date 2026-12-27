use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::evidence::Said;
use super::examples::Example;
use super::fit::loss;
use super::measure::{Band, Interval, bands, ranks};
use super::resample::by_ranking;
use super::shortlist::{by_prompt, text_of, within};
use crate::lesson_cache::selection_model::SelectionModel;

const BUDGETS: [f64; 2] = [0.5, 0.75];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Method {
    pub name: String,
    pub rows: usize,
    pub families: usize,
    pub auc: Option<Interval>,
    pub fitted_minus_this: Option<Interval>,
    pub applied_kept: Vec<Option<f64>>,
    pub used_kept: Vec<Option<f64>>,
}

struct Row<'a> {
    example: &'a Example,
    this: f64,
    fitted: f64,
}

pub fn budgets() -> Vec<f64> {
    BUDGETS.to_vec()
}

fn mean_rank(rows: &[Example]) -> Vec<Option<f64>> {
    let mut found: HashMap<i64, f64> = HashMap::new();
    for prompt in by_prompt(rows) {
        let column = |of: fn(&Example) -> f64| {
            let scores: Vec<f64> = prompt.iter().map(|row| of(row)).collect();
            ranks(&scores)
        };
        let situation = column(|row| row.inputs.situation.unwrap_or(0.0));
        let used = column(used_before);
        let of = prompt.len() as f64;
        for ((row, situation), used) in prompt.iter().zip(situation).zip(used) {
            found.insert(row.item_id, (situation + used) / (2.0 * of));
        }
    }
    rows.iter()
        .map(|row| found.get(&row.item_id).copied())
        .collect()
}

fn used_before(row: &Example) -> f64 {
    let record = row.inputs.record;
    (record.used as f64 + 1.0) / (record.judged.max(record.told) as f64 + 2.0)
}

fn asked(rows: &[Example]) -> Vec<Option<f64>> {
    rows.iter().map(Example::asked_our_model).collect()
}

pub fn compare(
    (model, share): (&SelectionModel, &SelectionModel),
    rows: &[Example],
) -> Vec<Method> {
    let rows = &settled_both_ways(rows);
    let each = |of: &dyn Fn(&Example) -> f64| rows.iter().map(|row| Some(of(row))).collect();
    let fitted: Vec<Option<f64>> = each(&|row| model.chances(&row.inputs).applicable);
    let methods: Vec<(&str, Vec<Option<f64>>)> = vec![
        ("fitted", fitted.clone()),
        ("match", each(&|row| row.inputs.recent_match.unwrap_or(0.0))),
        (
            "share of each lesson",
            each(&|row| share.chances(&row.inputs).applicable),
        ),
        ("mean of situation and earlier use ranks", mean_rank(rows)),
        ("local model, exact attempts", asked(rows)),
    ];
    methods
        .into_iter()
        .map(|(name, scores)| {
            let rows: Vec<Row<'_>> = rows
                .iter()
                .zip(scores)
                .zip(&fitted)
                .filter_map(|((example, this), fitted)| {
                    Some(Row {
                        example,
                        this: this?,
                        fitted: (*fitted)?,
                    })
                })
                .collect();
            method(name, &rows)
        })
        .collect()
}

fn method(name: &str, rows: &[Row<'_>]) -> Method {
    let family = |row: &Row<'_>| row.example.family_id;
    let [auc, fitted_minus_this] = by_ranking(
        rows,
        family,
        |row| ([row.this, row.fitted], row.example.applied()),
        |[this, fitted]| [*this, fitted.zip(*this).map(|(fitted, this)| fitted - this)],
    );
    let families: std::collections::HashSet<i64> = rows.iter().map(family).collect();
    Method {
        name: name.to_owned(),
        rows: rows.len(),
        families: families.len(),
        auc,
        fitted_minus_this,
        applied_kept: BUDGETS
            .map(|budget| kept(rows, budget, THAT_APPLIED))
            .to_vec(),
        used_kept: BUDGETS
            .map(|budget| kept(rows, budget, THAT_WERE_USED))
            .to_vec(),
    }
}

#[derive(Clone, Copy)]
struct Wanted {
    is: fn(&Said) -> bool,
    among: fn(&Example) -> bool,
    weight: fn(&Example) -> f64,
}

const THAT_APPLIED: Wanted = Wanted {
    is: |said| said.applied == Some(true),
    among: |_| true,
    weight: Example::weight,
};
const THAT_WERE_USED: Wanted = Wanted {
    is: |said| said.used == Some(true),
    among: Example::reached_the_session,
    weight: Example::weight_of_use,
};

fn kept(rows: &[Row<'_>], budget: f64, wanted: Wanted) -> Option<f64> {
    let score: HashMap<i64, f64> = rows
        .iter()
        .map(|row| (row.example.item_id, row.this))
        .collect();
    let of = |row: &Example| score.get(&row.item_id).copied().unwrap_or(0.0);
    let (mut kept, mut all) = (0.0, 0.0);
    let counted = rows.iter().map(|row| row.example);
    for mut prompt in by_prompt(counted.filter(|row| (wanted.among)(row))) {
        prompt.sort_by(|a, b| of(b).total_cmp(&of(a)));
        let texts: Vec<(f64, f64)> = prompt
            .iter()
            .map(|row| (1.0, text_of(row, (wanted.weight)(row))))
            .collect();
        let room = budget * texts.iter().map(|(_, text)| text).sum::<f64>();
        for (row, share) in prompt.iter().zip(within(room, &texts)) {
            let weight = if (wanted.is)(&row.said) {
                (wanted.weight)(row)
            } else {
                0.0
            };
            kept += share * weight;
            all += weight;
        }
    }
    (all > 0.0).then(|| kept / all)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reliability {
    pub log_loss: f64,
    pub always_the_rate: f64,
    pub bands: Vec<Band>,
}

fn settled_both_ways(rows: &[Example]) -> Vec<Example> {
    rows.iter()
        .filter(|row| row.said.applied.is_some())
        .cloned()
        .collect()
}

pub fn reliability(model: &SelectionModel, rows: &[Example]) -> Reliability {
    let rows = &settled_both_ways(rows);
    let scored: Vec<(f64, bool)> = rows
        .iter()
        .map(|row| (model.chances(&row.inputs).applicable, row.applied()))
        .collect();
    let applied = scored.iter().filter(|(_, applied)| *applied).count() as f64;
    let count = scored.len().max(1) as f64;
    let mean = |of: &dyn Fn(f64) -> f64| {
        scored
            .iter()
            .map(|(p, applied)| loss(of(*p), *applied))
            .sum::<f64>()
            / count
    };
    Reliability {
        log_loss: mean(&|p| p),
        always_the_rate: mean(&|_| applied / count),
        bands: bands(&scored),
    }
}

#[cfg(test)]
#[path = "methods_tests.rs"]
mod tests;
