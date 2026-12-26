use serde_json::{Map, Value, json};

use super::text::{Details, content_words, details_missing_from, negations, share};
use crate::lesson_relations::evidence::extract_polarity_spans;

pub struct PairText<'a> {
    pub newer: &'a str,
    pub older: &'a str,
}

fn flag(value: bool) -> Value {
    json!(f64::from(u8::from(value)))
}

pub fn features(pair: &PairText<'_>) -> Map<String, Value> {
    let (new_words, old_words) = (content_words(pair.newer), content_words(pair.older));
    let shared = new_words.intersection(&old_words).count();
    let all = new_words.union(&old_words).count();
    let (new_details, old_details) = (Details::of(pair.newer), Details::of(pair.older));
    let only_new = details_missing_from(pair.newer, pair.older).len();
    let only_old = details_missing_from(pair.older, pair.newer).len();
    let (new_not, old_not) = (negations(pair.newer), negations(pair.older));
    let resolves = !extract_polarity_spans(pair.newer).is_empty();
    let resolved = !extract_polarity_spans(pair.older).is_empty();
    let lengths = (pair.newer.chars().count(), pair.older.chars().count());
    Map::from_iter([
        ("word_overlap".to_owned(), json!(share(shared, all))),
        (
            "newer_words_in_older".to_owned(),
            json!(share(shared, new_words.len())),
        ),
        (
            "older_words_in_newer".to_owned(),
            json!(share(shared, old_words.len())),
        ),
        ("details_only_newer".to_owned(), json!(only_new as f64)),
        ("details_only_older".to_owned(), json!(only_old as f64)),
        (
            "details_kept".to_owned(),
            json!(1.0 - share(only_old, old_details.len().max(only_old))),
        ),
        ("details_newer".to_owned(), json!(new_details.len() as f64)),
        (
            "one_forbids".to_owned(),
            flag((new_not > 0) != (old_not > 0)),
        ),
        (
            "newer_says_resolved".to_owned(),
            flag(resolves && !resolved),
        ),
        (
            "length_ratio".to_owned(),
            json!(share(lengths.0.min(lengths.1), lengths.0.max(lengths.1))),
        ),
        ("newer_is_longer".to_owned(), flag(lengths.0 > lengths.1)),
        (
            "same_text".to_owned(),
            flag(same_text(pair.newer, pair.older)),
        ),
    ])
}

pub fn same_text(a: &str, b: &str) -> bool {
    let plain = |text: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
    };
    let (a_words, b_words) = (plain(a), plain(b));
    !a_words.is_empty() && a_words == b_words && Details::of(a) == Details::of(b)
}

#[cfg(test)]
#[path = "pair_tests.rs"]
mod tests;
