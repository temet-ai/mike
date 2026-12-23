use std::collections::{HashMap, HashSet};

use super::query_vectors::QueryVectors;
use super::relevance::fingerprint;

const CLEARLY_HIGHER: f32 = 0.15;

#[derive(Debug, Clone, Copy)]
pub enum MatchOn<'q> {
    Query,
    QueryOrStep {
        step: &'q str,
        held_at: &'q HashMap<i64, f32>,
        words_alone: bool,
    },
}

impl MatchOn<'_> {
    pub(super) fn cues(
        self,
        query: &str,
        vectors: Option<&QueryVectors>,
        documents: &[HashSet<String>],
    ) -> Vec<Cue> {
        let (texts, words_alone) = match self {
            Self::Query => (vec![query], true),
            Self::QueryOrStep {
                step, words_alone, ..
            } => (vec![query, step], words_alone),
        };
        texts
            .into_iter()
            .filter(|text| !text.is_empty())
            .map(|text| Cue::new(text, documents))
            .filter(|cue| words_alone || cue.is_embedded(vectors))
            .collect()
    }

    pub(super) fn holds_back(self, lesson_id: i64, relevance: f32) -> bool {
        match self {
            Self::Query => false,
            Self::QueryOrStep { held_at, .. } => held_at
                .get(&lesson_id)
                .is_some_and(|held| !clearly_higher(relevance, *held)),
        }
    }
}

pub fn clearly_higher(relevance: f32, held_at: f32) -> bool {
    relevance >= held_at + CLEARLY_HIGHER
}

pub(super) struct Cue {
    pub(super) key: String,
    pub(super) weights: HashMap<String, f32>,
}

impl Cue {
    fn new(text: &str, documents: &[HashSet<String>]) -> Self {
        Self {
            key: fingerprint(text),
            weights: query_weights(&terms(text), documents),
        }
    }

    pub(super) fn is_embedded(&self, vectors: Option<&QueryVectors>) -> bool {
        vectors.is_some_and(|vectors| vectors.contains(&self.key))
    }
}

pub(super) fn terms(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.len() > 2)
        .map(str::to_lowercase)
        .filter(|word| {
            !matches!(
                word.as_str(),
                "the" | "and" | "for" | "that" | "this" | "with" | "you" | "are"
            )
        })
        .collect()
}

fn query_weights(query: &HashSet<String>, documents: &[HashSet<String>]) -> HashMap<String, f32> {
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
