use std::collections::{BTreeSet, HashMap};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

const SHORTEST_WORD: usize = 3;
const PLURAL_FROM: usize = 5;
const COMMON: &[&str] = &[
    "about", "after", "again", "all", "also", "and", "any", "are", "because", "been", "before",
    "being", "but", "can", "could", "did", "does", "doing", "done", "each", "for", "from", "get",
    "got", "had", "has", "have", "her", "here", "him", "his", "how", "into", "its", "just", "let",
    "lets", "like", "make", "more", "most", "need", "not", "now", "off", "one", "only", "other",
    "our", "out", "over", "please", "same", "she", "should", "some", "still", "such", "than",
    "that", "the", "their", "them", "then", "there", "these", "they", "thing", "this", "those",
    "through", "too", "two", "use", "used", "using", "want", "was", "were", "what", "when",
    "where", "which", "while", "who", "why", "will", "with", "work", "would", "you", "your",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Words(BTreeSet<String>);

impl Words {
    pub fn of(text: &str) -> Self {
        Self(
            text.split(|c: char| !c.is_alphanumeric())
                .map(str::to_lowercase)
                .filter(|word| word.chars().count() >= SHORTEST_WORD)
                .map(singular)
                .filter(|word| !COMMON.contains(&word.as_str()))
                .collect(),
        )
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn shared(&self, other: &Self) -> usize {
        self.0.intersection(&other.0).count()
    }

    pub fn share_in(&self, other: &Self) -> f64 {
        ratio(self.shared(other) as f64, self.len() as f64)
    }

    pub fn overlap(&self, other: &Self) -> f64 {
        ratio(
            self.shared(other) as f64,
            self.0.union(&other.0).count() as f64,
        )
    }
}

fn singular(word: String) -> String {
    let is_plural = word.chars().count() >= PLURAL_FROM
        && word.ends_with('s')
        && !word.ends_with("ss")
        && !word.ends_with("us");
    if is_plural {
        word[..word.len() - 1].to_owned()
    } else {
        word
    }
}

fn ratio(part: f64, whole: f64) -> f64 {
    if whole > 0.0 { part / whole } else { 0.0 }
}

#[derive(Debug, Clone, Default)]
pub struct Rarity {
    texts: usize,
    holding: HashMap<String, usize>,
}

impl Rarity {
    pub fn among<'a>(texts: impl IntoIterator<Item = &'a Words>) -> Self {
        let mut rarity = Self::default();
        for words in texts {
            rarity.texts += 1;
            for word in &words.0 {
                *rarity.holding.entry(word.clone()).or_default() += 1;
            }
        }
        rarity
    }

    fn weight(&self, word: &str) -> f64 {
        let holding = self.holding.get(word).copied().unwrap_or(0);
        (1.0 + self.texts as f64 / (1.0 + holding as f64)).ln()
    }

    pub fn share(&self, asked: &Words, offered: &Words) -> f64 {
        let weigh = |words: &mut dyn Iterator<Item = &String>| -> f64 {
            words.map(|word| self.weight(word)).sum()
        };
        let shared = weigh(&mut asked.0.intersection(&offered.0));
        ratio(shared, weigh(&mut asked.0.iter()))
    }
}

pub fn leads(values: &[f64]) -> Vec<f64> {
    values
        .iter()
        .enumerate()
        .map(|(at, own)| {
            let best_other = values
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != at)
                .map(|(_, value)| *value)
                .fold(0.0, f64::max);
            own - best_other
        })
        .collect()
}

pub fn highest(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::max)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Numbers {
    named: Map<String, Value>,
    lacks_an_option: bool,
}

impl Numbers {
    pub fn set(&mut self, name: &str, value: f64) {
        if value.is_finite() {
            self.named.insert(name.to_owned(), rounded(value));
        }
    }

    pub fn of_option(&mut self, option: &str, name: &str, value: f64) {
        if option.is_empty() || option.contains('/') {
            self.lacks_an_option = true;
        } else {
            self.set(&format!("opt/{option}/{name}"), value);
        }
    }

    pub fn into_value(self) -> Value {
        if self.lacks_an_option {
            return Value::Object(Map::new());
        }
        Value::Object(self.named)
    }
}

pub fn short_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub const NUMBERS_KEY: &str = "_learning";

pub fn with_numbers(mut state: Value, of_questions: Vec<(String, Value)>) -> Value {
    if let Some(facts) = state.as_object_mut()
        && !of_questions.is_empty()
    {
        facts.insert(
            NUMBERS_KEY.to_owned(),
            Value::Object(of_questions.into_iter().collect()),
        );
    }
    state
}

fn rounded(value: f64) -> Value {
    Value::from((value * 1e6).round() / 1e6)
}

pub fn flag(is_so: bool) -> f64 {
    f64::from(u8::from(is_so))
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

fn next_mention(text: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text.get(from..)?.find(name).map(|found| from + found) {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        if !before.is_some_and(is_name_char) && !after.is_some_and(is_name_char) {
            return Some(at);
        }
        from = at + name.len();
    }
    None
}

pub fn mentions(text: &str, name: &str) -> bool {
    !name.is_empty()
        && next_mention(&text.to_ascii_lowercase(), &name.to_ascii_lowercase()).is_some()
}

pub fn without_mentions(text: &str, name: &str) -> String {
    let name = name.to_ascii_lowercase();
    let mut kept = text.to_owned();
    if name.is_empty() {
        return kept;
    }
    while let Some(at) = next_mention(&kept.to_ascii_lowercase(), &name) {
        kept.replace_range(at..at + name.len(), " ");
    }
    kept
}

#[cfg(test)]
#[path = "likeness_tests.rs"]
mod tests;
