use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::blocked_jev::{UNKNOWN, dialogs};
use super::blocked_signatures::{SIGNATURES, is_choice, plain};
use crate::llm::decisions::trace::keys;

const LAST_LINES: usize = 12;

fn words(text: &str) -> BTreeSet<String> {
    text.split(|letter: char| !letter.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn share_of(phrase: &str, shown: &BTreeSet<String>) -> f64 {
    let wanted = words(phrase);
    wanted.intersection(shown).count() as f64 / wanted.len().max(1) as f64
}

fn best_phrase(dialog: &str, shown: &BTreeSet<String>) -> f64 {
    SIGNATURES
        .iter()
        .filter(|(_, named)| *named == dialog)
        .map(|(phrase, _)| share_of(phrase, shown))
        .fold(0.0, f64::max)
}

fn visible(screen: &str) -> Vec<String> {
    plain(screen)
        .lines()
        .map(str::trim)
        .filter(|line| line.chars().any(char::is_alphanumeric))
        .map(str::to_owned)
        .collect()
}

pub fn numbers(screen: &str) -> Value {
    let lines = visible(screen);
    let whole = words(&lines.join(" "));
    let end = words(&lines[lines.len().saturating_sub(LAST_LINES)..].join(" "));
    let mut found = Map::new();
    let (mut best, mut best_at_the_end) = (0.0_f64, 0.0_f64);
    for (dialog, _, meaning) in dialogs() {
        let (phrase, at_the_end) = (best_phrase(dialog, &whole), best_phrase(dialog, &end));
        best = best.max(phrase);
        best_at_the_end = best_at_the_end.max(at_the_end);
        for (name, value) in [
            ("phrase", phrase),
            ("phrase_at_the_end", at_the_end),
            ("meaning", share_of(meaning, &whole)),
        ] {
            found.insert(format!("opt/{dialog}/{name}"), json!(value));
        }
    }
    let waits = lines.iter().any(|line| is_choice(line));
    for (name, value) in [
        ("none", 1.0),
        ("none_best_phrase", best),
        ("none_best_at_the_end", best_at_the_end),
        ("none_without_a_choice", f64::from(u8::from(!waits))),
    ] {
        found.insert(format!("opt/{UNKNOWN}/{name}"), json!(value));
    }
    Value::Object(found)
}

fn changes(word: &str) -> bool {
    word.contains('/') || word.chars().any(|letter| letter.is_ascii_digit())
}

pub fn screen_key(screen: &str) -> String {
    let shown: Vec<String> = visible(screen)
        .iter()
        .map(|line| {
            line.split_whitespace()
                .filter(|word| !changes(word))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    format!("screen:{}", keys::hash_of(&json!(shown)))
}

#[cfg(test)]
#[path = "blocked_features_tests.rs"]
mod tests;
