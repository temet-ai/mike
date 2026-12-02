use serde::Serialize;
use serde_json::Value;

use super::grade::rerank_all;
use super::search_decide::{self, SearchJev};
use crate::search_ranking::tuning::GradeCandidate;
use crate::semantic::KnowledgeState;
use crate::settings::memory_prompts::{
    RERANK_GRADING_PROMPT, RERANK_GRADING_PROMPT_KEY, text_from_rows,
};

#[cfg(test)]
#[path = "first_ten_prompt_tests.rs"]
mod prompt_tests;

pub const FIRST_TEN: usize = 10;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResultGrade {
    pub reference: String,
    pub position: usize,
    pub query_score: Option<f64>,
    pub turn_score: Option<f64>,
    pub relevant: Option<bool>,
}

pub struct Graded {
    pub results: Vec<ResultGrade>,
    pub relevant: Vec<String>,
}

pub struct Scored<'a> {
    pub candidates: &'a [GradeCandidate],
    pub texts: &'a [Option<String>],
    pub jev: Option<&'a SearchJev>,
    pub query: &'a str,
    pub turn_prompt: Option<&'a str>,
    pub used: &'a [String],
    pub event_id: i64,
}

pub fn first_ten_references(returned: &Value) -> Vec<String> {
    returned
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["reference"].as_str().map(str::to_owned))
                .take(FIRST_TEN)
                .collect()
        })
        .unwrap_or_default()
}

pub fn turn_query(query: &str, turn_prompt: Option<&str>) -> Option<String> {
    turn_query_with(RERANK_GRADING_PROMPT, query, turn_prompt)
}

pub fn turn_query_with(template: &str, query: &str, turn_prompt: Option<&str>) -> Option<String> {
    let prompt = turn_prompt.map(str::trim).filter(|p| !p.is_empty())?;
    Some(fill(template, query, prompt))
}

pub fn grading_template_from_rows(rows: &[(String, Value)]) -> String {
    text_from_rows(rows, RERANK_GRADING_PROMPT_KEY, RERANK_GRADING_PROMPT)
}

fn fill(template: &str, query: &str, turn: &str) -> String {
    let mut out = String::with_capacity(template.len() + query.len() + turn.len());
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        rest = if let Some(after) = tail.strip_prefix("{query}") {
            out.push_str(query);
            after
        } else if let Some(after) = tail.strip_prefix("{turn}") {
            out.push_str(turn);
            after
        } else {
            out.push('{');
            &tail[1..]
        };
    }
    out.push_str(rest);
    out
}

pub async fn grade_first_ten(
    state: &KnowledgeState,
    references: &[String],
    turn_query: Option<&str>,
    scored: &Scored<'_>,
) -> Graded {
    let query_scores = query_scores(state, references, scored).await;
    let turn_scores = text_scores(state, turn_query, scored.texts).await;
    let threshold = state.rerank_service().current_config().rescue_score;
    let mut results: Vec<ResultGrade> = references
        .iter()
        .zip(query_scores.into_iter().zip(turn_scores))
        .enumerate()
        .map(
            |(index, (reference, (query_score, turn_score)))| ResultGrade {
                reference: reference.clone(),
                position: index + 1,
                query_score,
                turn_score,
                relevant: relevance(query_score, turn_score, threshold),
            },
        )
        .collect();
    if let Some(jev) = scored.jev {
        let texts: Vec<Option<&str>> = scored.texts.iter().map(Option::as_deref).collect();
        search_decide::grade(jev, scored, &mut results, &texts).await;
    }
    let relevant = results
        .iter()
        .filter(|r| r.relevant == Some(true))
        .map(|r| r.reference.clone())
        .collect();
    Graded { results, relevant }
}

async fn query_scores(
    state: &KnowledgeState,
    references: &[String],
    scored: &Scored<'_>,
) -> Vec<Option<f64>> {
    let known: Vec<Option<f64>> = references
        .iter()
        .map(|reference| {
            scored
                .candidates
                .iter()
                .find(|c| &c.reference == reference)
                .and_then(|c| c.rerank_score)
        })
        .collect();
    let unscored: Vec<Option<String>> = known
        .iter()
        .zip(scored.texts)
        .map(|(score, text)| score.is_none().then(|| text.clone()).flatten())
        .collect();
    let rescored = text_scores(state, Some(scored.query), &unscored).await;
    known
        .into_iter()
        .zip(rescored)
        .map(|(known, rescored)| known.or(rescored))
        .collect()
}

async fn text_scores(
    state: &KnowledgeState,
    query: Option<&str>,
    texts: &[Option<String>],
) -> Vec<Option<f64>> {
    let none = vec![None; texts.len()];
    let Some(query) = query.filter(|q| !q.trim().is_empty()) else {
        return none;
    };
    let slots: Vec<(usize, String)> = texts
        .iter()
        .enumerate()
        .filter_map(|(slot, text)| text.clone().map(|text| (slot, text)))
        .collect();
    if slots.is_empty() {
        return none;
    }
    let documents: Vec<String> = slots.iter().map(|(_, text)| text.clone()).collect();
    let Some(scores) = rerank_all(state, query, &documents).await else {
        return none;
    };
    let mut out = none;
    for ((slot, _), score) in slots.iter().zip(scores) {
        if let Some(entry) = out.get_mut(*slot) {
            *entry = score;
        }
    }
    out
}

pub fn relevance(
    query_score: Option<f64>,
    turn_score: Option<f64>,
    threshold: f64,
) -> Option<bool> {
    match (query_score, turn_score) {
        (None, None) => None,
        (q, t) => Some(q.is_some_and(|s| s >= threshold) || t.is_some_and(|s| s >= threshold)),
    }
}
