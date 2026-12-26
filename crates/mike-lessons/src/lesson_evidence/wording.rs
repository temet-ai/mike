use serde_json::{Map, Value, json};

use super::text::{Details, negations, share};

const CONDITIONS: [&str; 9] = [
    "when", "if", "before", "after", "while", "unless", "until", "whenever", "once",
];
const ORDERS: [&str; 16] = [
    "always", "must", "should", "never", "use", "run", "keep", "check", "ask", "write", "read",
    "leave", "put", "set", "make", "stop",
];
const PAST: [&str; 9] = [
    "was", "were", "had", "did", "went", "ran", "landed", "shipped", "found",
];
const PERSON_WORDS: [&str; 7] = ["dawid", "operator", "he", "his", "him", "user", "reply"];
const PROGRAM_WORDS: [&str; 8] = [
    "seat",
    "fleet",
    "worker",
    "stage",
    "unattended",
    "brief",
    "spawned",
    "subagent",
];

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn how_many(words: &[String], of: &[&str]) -> f64 {
    words
        .iter()
        .filter(|word| of.contains(&word.as_str()))
        .count() as f64
}

fn is_past(word: &str) -> bool {
    PAST.contains(&word) || (word.chars().count() > 4 && word.ends_with("ed"))
}

fn is_date(word: &str) -> bool {
    let parts: Vec<&str> = word.split('-').collect();
    matches!(parts.as_slice(), [year, month, day]
        if year.len() == 4 && month.len() <= 2 && day.len() <= 2
            && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())))
}

fn is_hash(word: &str) -> bool {
    word.len() >= 7
        && word.chars().all(|c| c.is_ascii_hexdigit())
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

pub fn features(text: &str) -> Map<String, Value> {
    let words = words(text);
    let details = Details::of(text);
    let marks: Vec<&str> = text
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .collect();
    let first = words.first().map(String::as_str).unwrap_or_default();
    let numbers = [
        ("chars", text.trim().chars().count() as f64),
        ("negations", negations(text) as f64),
        ("conditions", how_many(&words, &CONDITIONS)),
        ("orders", how_many(&words, &ORDERS)),
        (
            "opens_with_an_order",
            f64::from(u8::from(ORDERS.contains(&first) || first == "do")),
        ),
        (
            "opens_with_a_condition",
            f64::from(u8::from(CONDITIONS.contains(&first))),
        ),
        (
            "past_words",
            share(words.iter().filter(|w| is_past(w)).count(), words.len()),
        ),
        ("dates", marks.iter().filter(|w| is_date(w)).count() as f64),
        ("hashes", marks.iter().filter(|w| is_hash(w)).count() as f64),
        ("code", details.code.len() as f64),
        ("paths", details.paths.len() as f64),
        ("flags", details.flags.len() as f64),
        ("numbers", details.numbers.len() as f64),
        ("person_words", how_many(&words, &PERSON_WORDS)),
        ("program_words", how_many(&words, &PROGRAM_WORDS)),
    ];
    numbers
        .into_iter()
        .map(|(name, value)| (name.to_owned(), json!(value)))
        .collect()
}

#[cfg(test)]
#[path = "wording_tests.rs"]
mod tests;
