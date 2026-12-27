use serde_json::{Value, json};

use super::case::Case;
use super::fit::{Fitted, PULLS, weighted};
use super::model::{Kind, Model};
use super::population_fit::Score;
use super::study::{Setting, calibrated};

const MIN_COLUMNS: usize = 32;

fn word(name: &str) -> bool {
    name.rsplit_once('~').is_some_and(|(_, slot)| {
        slot.len() == 2 && slot.bytes().all(|c| (b'a'..=b'p').contains(&c))
    })
}

fn changed(model: &Model, factor: Option<f64>) -> Model {
    let mut next = model.clone();
    if let Some(k) = factor {
        for column in &mut next.inputs {
            if word(&column.name) {
                column.spread *= k;
            }
        }
    } else {
        next.inputs.retain(|i| !word(&i.name));
    }
    next
}

pub(super) fn choose(
    ordinary: Fitted,
    train: &[&Case],
    calibration: &[&Case],
    setting: &Setting<'_>,
) -> (Fitted, Option<Value>) {
    let model = &ordinary.model;
    let words = model.inputs.iter().filter(|i| word(&i.name)).count();
    if model.kind != Kind::YesNo
        || PULLS.last() != Some(&ordinary.pull)
        || words < MIN_COLUMNS
        || words == model.inputs.len()
    {
        return (ordinary, None);
    }
    let includes_phrases = model
        .inputs
        .iter()
        .any(|i| super::ngram_fit::ngram(&i.name));
    let before = Score::of(calibration, model, setting);
    let mut loss = before.log_loss;
    let mut best = None;
    let mut selected = Some(1.0);
    let mut results = Vec::new();
    for factor in [Some(3.0), Some(10.0), None] {
        if includes_phrases && factor.is_none() {
            continue;
        }
        let blank = changed(model, factor);
        let Some(next) = weighted(&blank, train, calibration, |_| 1.0) else {
            continue;
        };
        let fit = calibrated(next, calibration, setting);
        let score = Score::of(calibration, &fit.model, setting);
        let safe = score.no_more_errors(&before);
        results.push(json!({"factor": factor, "log_loss": score.log_loss, "safe": safe}));
        if safe && score.log_loss < loss {
            loss = score.log_loss;
            selected = factor;
            best = Some(fit);
        }
    }
    let report = json!({
        "word_columns": words,
        "initial_loss": before.log_loss,
        "selected_factor": selected,
        "calibration": results,
    });
    (best.unwrap_or(ordinary), Some(report))
}

#[cfg(test)]
mod tests {
    use super::{changed, word};
    use crate::llm::decisions::learning::case::cases_of;
    use crate::llm::decisions::learning::fit::fit;
    use crate::llm::decisions::learning::made_up_cases::{day, evidence};
    use anyhow::{Context, Result};
    use serde_json::json;
    use std::collections::BTreeSet;

    #[test]
    fn penalty_changes_only_hashed_words_and_can_remove_them() -> Result<()> {
        assert!(word("ng3.asked~ap"));
        assert!(!word("number~xx"));
        let rows: Vec<_> = (0..12)
            .map(|id| {
                let value = id % 2;
                evidence(
                    id,
                    day(id + 1),
                    json!({"asked~ap": value, "fact": value}),
                    &(value == 1).to_string(),
                )
            })
            .collect();
        let cases = cases_of(&rows, &BTreeSet::new());
        let all: Vec<_> = cases.usable.iter().collect();
        let base = fit(&all[..8], &all[8..]).context("fit")?.model;
        let stronger = changed(&base, Some(3.0));
        assert_eq!(stronger.inputs[0].spread, base.inputs[0].spread * 3.0);
        assert_eq!(stronger.inputs[1], base.inputs[1]);
        let facts = changed(&base, None);
        assert_eq!(facts.inputs, base.inputs[1..]);
        Ok(())
    }
}
