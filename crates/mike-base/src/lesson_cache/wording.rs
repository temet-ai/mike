use std::collections::{HashMap, HashSet};

const SHORTEST_NAME: usize = 4;
const COMMON: [&str; 8] = ["the", "and", "for", "that", "this", "with", "you", "are"];

pub fn terms(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 2)
        .map(str::to_lowercase)
        .filter(|word| !COMMON.contains(&word.as_str()))
        .collect()
}

pub fn names(text: &str) -> HashSet<String> {
    text.split('`')
        .enumerate()
        .flat_map(|(at, part)| {
            let quoted = at % 2 == 1;
            part.split_whitespace().map(bare).filter(move |word| {
                word.len() >= SHORTEST_NAME && (quoted || looks_like_name(word))
            })
        })
        .map(str::to_lowercase)
        .collect()
}

fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

fn looks_like_name(word: &str) -> bool {
    word.contains(['/', '_']) || word.contains("::") || has_inner_dot(word)
}

fn has_inner_dot(word: &str) -> bool {
    word.split_once('.').is_some_and(|(before, after)| {
        before.chars().any(char::is_alphabetic) && after.starts_with(char::is_alphabetic)
    })
}

pub fn share_of(wanted: &HashSet<String>, present: &HashSet<String>) -> f64 {
    let found = wanted.iter().filter(|word| present.contains(*word)).count();
    found as f64 / wanted.len().max(1) as f64
}

#[derive(Debug, Default)]
pub struct Wording {
    terms: HashSet<String>,
    names: HashSet<String>,
}

impl Wording {
    pub fn of(text: &str) -> Self {
        Self {
            terms: terms(text),
            names: names(text),
        }
    }

    pub fn terms(&self) -> &HashSet<String> {
        &self.terms
    }

    pub fn names_match(&self, lesson: &str) -> f64 {
        share_of(&names(lesson), &self.names)
    }

    pub fn words_match(&self, lesson: &str) -> f64 {
        share_of(&terms(lesson), &self.terms)
    }
}

pub fn query_weights<'a>(
    query: &HashSet<String>,
    texts: impl Iterator<Item = &'a str>,
) -> HashMap<String, f32> {
    let documents: Vec<_> = texts.map(terms).collect();
    query
        .iter()
        .map(|word| {
            let frequency = documents
                .iter()
                .filter(|words| words.contains(word))
                .count();
            let weight = ((documents.len() as f32 + 1.0) / (frequency as f32 + 1.0)).ln() + 0.1;
            (word.clone(), weight)
        })
        .collect()
}

pub fn lexical(query: &HashMap<String, f32>, lesson: &str) -> f32 {
    let words = terms(lesson);
    let matching: f32 = query
        .iter()
        .filter(|(word, _)| words.contains(*word))
        .map(|(_, weight)| weight)
        .sum();
    let total: f32 = query.values().sum();
    matching / total.max(1.0) / (1.0 + words.len() as f32 / 40.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_quoted_words_and_words_shaped_like_paths_or_symbols() {
        let found = names("Run `scripts/cx nextest`, then read docs/SCHEMA.md or `ls`. Keep it.");
        let mut found: Vec<_> = found.into_iter().collect();
        found.sort();
        assert_eq!(found, ["docs/schema.md", "nextest", "scripts/cx"]);
    }

    #[test]
    fn names_match_is_the_share_of_the_lessons_names_that_the_prompt_has() {
        let prompt = Wording::of("scripts/cx fails on omit");
        let half = prompt.names_match("Use `scripts/cx` and never `cargo-sweep`");
        assert!((half - 0.5).abs() < 1e-9);
        assert!(prompt.names_match("Be brief").abs() < 1e-9);
    }
}
