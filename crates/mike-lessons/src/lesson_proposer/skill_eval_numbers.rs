use std::collections::BTreeMap;

use serde_json::Value;

use super::pick::NONE_KEY;
use crate::llm::decisions::likeness::{Numbers, Rarity, Words, flag, highest, leads};

const SHORT_MESSAGE_WORDS: usize = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
pub struct Loaded {
    pub sessions: i64,
    pub in_this_session: bool,
}

pub type History = BTreeMap<String, Loaded>;

pub fn of_message(message: &str, skills: &[(String, String)], history: &History) -> Value {
    let asked = Words::of(message);
    let described: Vec<Words> = skills
        .iter()
        .map(|(name, description)| Words::of(&format!("{name} {description}")))
        .collect();
    let rarity = Rarity::among(&described);
    let said: Vec<f64> = described
        .iter()
        .map(|words| rarity.share(&asked, words))
        .collect();
    let said_leads = leads(&said);
    let mut numbers = Numbers::default();
    for (at, (name, _)) in skills.iter().enumerate() {
        let loaded = history.get(name).copied().unwrap_or_default();
        for (number, value) in [
            ("said", said[at]),
            ("said_lead", said_leads[at]),
            ("name", Words::of(name).share_in(&asked)),
            ("loaded_before", (loaded.sessions.max(0) as f64).ln_1p()),
            ("loaded_here", flag(loaded.in_this_session)),
        ] {
            numbers.of_option(name, number, value);
        }
    }
    for (number, value) in [
        ("none", 1.0),
        ("none_said", highest(&said)),
        ("none_short", flag(asked.len() <= SHORT_MESSAGE_WORDS)),
        ("none_offered", (skills.len() as f64).ln_1p()),
    ] {
        numbers.of_option(NONE_KEY, number, value);
    }
    numbers.into_value()
}

#[cfg(test)]
#[path = "skill_eval_numbers_tests.rs"]
mod tests;
