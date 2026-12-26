use serde_json::{Value, json};

use super::shown::{SHOWN_CHARS, SHOWN_RESULTS};
use crate::llm::decisions::likeness::{Numbers, Rarity, Words, flag, leads};

const KINDS: [&str; 7] = [
    "artifact",
    "lesson",
    "learning",
    "turn",
    "correction",
    "note",
    "work_thread",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub reference: String,
    pub score: Option<f64>,
    pub rerank_score: Option<f64>,
    pub text: Option<String>,
}

pub fn option_key(position: usize) -> String {
    format!("result_{position}")
}

fn first_letters(text: &str) -> String {
    text.chars().take(SHOWN_CHARS).collect()
}

impl Placed {
    pub fn of_logged(entry: &Value) -> Option<Self> {
        Some(Self {
            reference: entry["reference"].as_str()?.to_owned(),
            score: entry["score"].as_f64(),
            rerank_score: entry["rerank_score"].as_f64(),
            text: entry["shown"].as_str().map(first_letters),
        })
    }

    pub fn as_logged(&self) -> Value {
        json!({
            "reference": self.reference,
            "score": self.score,
            "rerank_score": self.rerank_score,
            "shown": self.text,
        })
    }

    pub fn of_answer(item: &Value) -> Option<Self> {
        Some(Self {
            reference: item["reference"].as_str()?.to_owned(),
            score: item["rank"].as_f64(),
            rerank_score: item["rerank_score"].as_f64(),
            text: item["excerpt"].as_str().map(first_letters),
        })
    }
}

pub fn exposed(results: Vec<Placed>) -> Vec<Placed> {
    let mut first = results;
    first.truncate(SHOWN_RESULTS);
    first
}

fn kind_of(reference: &str) -> &str {
    reference.split(':').next().unwrap_or_default()
}

pub fn of_the_order(query: &str, results: &[Placed]) -> Value {
    let asked = Words::of(query);
    let texts: Vec<Words> = results
        .iter()
        .map(|result| Words::of(result.text.as_deref().unwrap_or_default()))
        .collect();
    let rarity = Rarity::among(&texts);
    let said: Vec<f64> = texts
        .iter()
        .map(|words| rarity.share(&asked, words))
        .collect();
    let said_leads = leads(&said);
    let mut numbers = Numbers::default();
    for (at, result) in results.iter().enumerate() {
        let option = option_key(at + 1);
        for (name, value) in [
            ("place", 1.0 / (at as f64 + 1.0)),
            ("first", flag(at == 0)),
            ("rerank", result.rerank_score.unwrap_or(0.0)),
            ("missing:rerank", flag(result.rerank_score.is_none())),
            ("score", result.score.unwrap_or(0.0)),
            ("said", said[at]),
            ("said_lead", said_leads[at]),
            ("missing:text", flag(result.text.is_none())),
        ] {
            numbers.of_option(&option, name, value);
        }
        for kind in KINDS {
            if kind_of(&result.reference) == kind {
                numbers.of_option(&option, &format!("kind_{kind}"), 1.0);
            }
        }
    }
    numbers.into_value()
}

#[derive(Debug, Clone, Copy)]
pub struct Graded<'a> {
    pub position: usize,
    pub text: &'a str,
    pub query_score: Option<f64>,
    pub turn_score: Option<f64>,
}

pub fn of_result(query: &str, turn_prompt: Option<&str>, result: Graded<'_>) -> Value {
    let words = Words::of(result.text);
    let mut numbers = Numbers::default();
    for (name, value) in [
        ("place", 1.0 / result.position.max(1) as f64),
        ("query_score", result.query_score.unwrap_or(0.0)),
        ("missing:query_score", flag(result.query_score.is_none())),
        ("turn_score", result.turn_score.unwrap_or(0.0)),
        ("missing:turn_score", flag(result.turn_score.is_none())),
        ("query_said", Words::of(query).share_in(&words)),
        (
            "turn_said",
            Words::of(turn_prompt.unwrap_or_default()).share_in(&words),
        ),
    ] {
        numbers.set(name, value);
    }
    numbers.into_value()
}

#[cfg(test)]
#[path = "numbers_tests.rs"]
mod tests;
