use std::collections::BTreeMap;

use serde_json::Value;

use super::tag_decide::NONE_KEY;
use crate::llm::decisions::likeness::{Numbers, Words, highest, leads};

#[derive(Default)]
struct Examples {
    similarity: Vec<f64>,
    words: Vec<f64>,
}

fn by_pattern(correction: &Value) -> BTreeMap<&str, Examples> {
    let said = Words::of(correction["text"].as_str().unwrap_or_default());
    let mut patterns: BTreeMap<&str, Examples> = BTreeMap::new();
    let listed = correction["pattern_examples"].as_array();
    for example in listed.into_iter().flatten() {
        let Some(pattern) = example["pattern"].as_str().filter(|p| !p.is_empty()) else {
            continue;
        };
        let words = Words::of(example["text"].as_str().unwrap_or_default());
        let examples = patterns.entry(pattern).or_default();
        examples
            .similarity
            .push(example["similarity"].as_f64().unwrap_or(0.0));
        examples.words.push(said.overlap(&words));
    }
    patterns
}

pub fn of_correction(correction: &Value) -> Value {
    let patterns = by_pattern(correction);
    let nearest: Vec<f64> = patterns
        .values()
        .map(|examples| highest(&examples.similarity))
        .collect();
    let nearest_leads = leads(&nearest);
    let in_all: usize = patterns.values().map(|e| e.similarity.len()).sum();
    let mut numbers = Numbers::default();
    for (at, (pattern, examples)) in patterns.iter().enumerate() {
        for (name, value) in [
            ("nearest", nearest[at]),
            ("nearest_lead", nearest_leads[at]),
            ("words", highest(&examples.words)),
            (
                "share",
                examples.similarity.len() as f64 / in_all.max(1) as f64,
            ),
        ] {
            numbers.of_option(pattern, name, value);
        }
    }
    let said = Words::of(correction["text"].as_str().unwrap_or_default());
    for (name, value) in [
        ("none", 1.0),
        ("none_nearest", highest(&nearest)),
        ("none_length", (said.len() as f64).ln_1p()),
    ] {
        numbers.of_option(NONE_KEY, name, value);
    }
    numbers.into_value()
}

#[cfg(test)]
#[path = "pattern_numbers_tests.rs"]
mod tests;
