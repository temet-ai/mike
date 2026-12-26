use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use super::candidates::{Candidate, Reply};
use super::{NONE, key};
use crate::llm::decisions::text::head_chars;

pub const VERSION: &str = "mail_which_v1";
const READ_CHARS: usize = 4000;
const MOST_WORDS: usize = 20;
const MOST_REFERENCES: usize = 5;
const MANY_BACK: f64 = 8.0;
const LONG_AGO: f64 = 12.0;
const SHA_CHARS: std::ops::RangeInclusive<usize> = 7..=40;
const COMMON: &[&str] = &[
    "the", "an", "and", "or", "of", "to", "in", "is", "it", "for", "on", "that", "this", "with",
    "as", "be", "are", "was", "at", "by", "you", "we", "not", "have", "has", "do", "does", "your",
    "my", "from", "if", "but", "so", "will", "can", "no", "yes", "its", "all", "me", "our", "they",
    "he", "she", "them", "then", "there", "what", "which", "when", "who", "how", "been", "had",
    "were", "would", "should", "could", "than", "into", "out", "up", "now", "also", "just", "any",
];

fn part_of_a_word(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || "_./#-".contains(letter)
}

fn words(text: &str) -> BTreeSet<String> {
    head_chars(text, READ_CHARS)
        .to_lowercase()
        .split(|letter| !part_of_a_word(letter))
        .map(|word| word.trim_matches(|letter| "./-".contains(letter)))
        .filter(|word| word.len() >= 2 && !COMMON.contains(word))
        .map(str::to_owned)
        .collect()
}

fn is_reference(word: &str) -> bool {
    let numbered = word
        .strip_prefix('#')
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
    let hash = SHA_CHARS.contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_hexdigit())
        && word.bytes().any(|b| b.is_ascii_digit());
    let file = word.contains('/')
        || word
            .rsplit_once('.')
            .is_some_and(|(name, kind)| !name.is_empty() && (2..=6).contains(&kind.len()));
    numbered || hash || file
}

fn overlap(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let shared = a.intersection(b).count() as f64;
    let size = (a.len() * b.len()).max(1) as f64;
    shared / size.sqrt()
}

fn held_by(all: &[BTreeSet<String>]) -> BTreeMap<&str, usize> {
    let mut held = BTreeMap::new();
    for word in all.iter().flatten() {
        *held.entry(word.as_str()).or_insert(0) += 1;
    }
    held
}

fn numbers(name: &str, given: [(&str, f64); 6]) -> impl Iterator<Item = (String, Value)> {
    given
        .map(|(feature, number)| (format!("opt/{name}/{feature}"), json!(number)))
        .into_iter()
}

pub fn of_choice(reply: &Reply<'_>, candidates: &[Candidate]) -> Value {
    let said = words(reply.body);
    let theirs: Vec<BTreeSet<String>> = candidates.iter().map(|c| words(&c.body)).collect();
    let held = held_by(&theirs);
    let newest = candidates.len().saturating_sub(1);
    let last_at = candidates.last().map(|c| c.queued_at);
    let mut flat = Map::new();
    for (at, (candidate, words)) in candidates.iter().zip(&theirs).enumerate() {
        let own: Vec<&String> = said
            .intersection(words)
            .filter(|word| held.get(word.as_str()) == Some(&1))
            .collect();
        let references = own.iter().filter(|word| is_reference(word)).count();
        let before = last_at.map_or(0, |last| (last - candidate.queued_at).num_seconds().max(0));
        flat.extend(numbers(
            &key(at),
            [
                ("newest", f64::from(u8::from(at == newest))),
                ("back", (newest - at) as f64 / MANY_BACK),
                ("before_newest", (before as f64).ln_1p() / LONG_AGO),
                ("overlap", overlap(&said, words)),
                (
                    "own_words",
                    own.len().min(MOST_WORDS) as f64 / MOST_WORDS as f64,
                ),
                (
                    "own_references",
                    references.min(MOST_REFERENCES) as f64 / MOST_REFERENCES as f64,
                ),
            ],
        ));
        let after_last_sent = f64::from(u8::from(candidate.came_after_last_sent));
        flat.insert(
            format!("opt/{}/after_last_sent", key(at)),
            json!(after_last_sent),
        );
    }
    let nothing_new = !candidates.iter().any(|one| one.came_after_last_sent);
    let since = last_at.map_or(0, |last| (reply.written_at - last).num_seconds().max(0));
    let most = |name: &str| {
        (0..candidates.len())
            .filter_map(|at| flat.get(&format!("opt/{}/{name}", key(at)))?.as_f64())
            .fold(0.0, f64::max)
    };
    let of_none = [
        ("none", 1.0),
        ("none_nothing_new", f64::from(u8::from(nothing_new))),
        ("none_since_newest", (since as f64).ln_1p() / LONG_AGO),
        ("none_overlap", most("overlap")),
        ("none_own_words", most("own_words")),
        ("none_own_references", most("own_references")),
    ];
    flat.extend(numbers(NONE, of_none));
    Value::Object(flat)
}

#[cfg(test)]
#[path = "features_tests.rs"]
mod tests;
