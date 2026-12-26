use std::collections::BTreeMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use tokio::time::Instant;

use super::example::MOST_FEATURES;
use super::features::{OWN_NUMBERS, features_of};
use super::served::served;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::store::persistence::{PersistError, PersistHandle};

const BUDGET: Duration = Duration::from_millis(5);
pub(super) const ENCODER: &str = "embeddinggemma-768-first128-v1";
const WIDTH: usize = 128;
pub(super) const PREFIX: &str = "gemma128_v1.";

#[derive(sqlx::FromRow)]
struct Vector {
    role: String,
    chunks: Vec<String>,
    vector: String,
}

fn same_text(mut expected: &str, chunks: &[String]) -> bool {
    for (i, chunk) in chunks.iter().enumerate() {
        if i > 0 {
            expected = expected.trim_start();
        }
        let Some(rest) = expected.strip_prefix(chunk) else {
            return false;
        };
        if chunk.is_empty() {
            return false;
        }
        expected = rest;
    }
    !chunks.is_empty() && expected.is_empty()
}

fn one<'a>(state: &'a Value, names: &[&str]) -> Option<&'a str> {
    let mut found = names.iter().filter_map(|name| state.get(*name));
    let value = found.next()?.as_str()?;
    (found.next().is_none() && !value.trim().is_empty()).then_some(value)
}

fn expected<'a>(state: &'a Value, role: &str) -> Option<&'a str> {
    match role {
        "prompt" => one(
            state,
            &[
                "operator_request",
                "program_request",
                "operator_prompt",
                "program_prompt",
            ],
        ),
        "assistant" => one(state, &["assistant_turn_end", "final_reply"]),
        "reply" => one(state, &["operator_next_message", "program_next_message"]),
        "lesson" => one(state.get("memory")?, &["text"]),
        _ => None,
    }
}

fn project(state: &Value, row: &Vector) -> Option<Map<String, Value>> {
    if !same_text(expected(state, &row.role)?, &row.chunks) {
        return None;
    }
    let values: Vec<f64> = serde_json::from_str(&row.vector).ok()?;
    if values.len() != 768 || values.iter().any(|x| !x.is_finite()) {
        return None;
    }
    let head = &values[..WIDTH];
    let norm = head.iter().map(|x| x * x).sum::<f64>().sqrt();
    if !norm.is_finite() || norm <= 0.0 {
        return None;
    }
    Some(
        head.iter()
            .enumerate()
            .map(|(i, x)| {
                let key = format!("{PREFIX}{}.{i:03}", row.role);
                (
                    key,
                    Value::from((x / norm * 1_000_000.0).round() / 1_000_000.0),
                )
            })
            .collect(),
    )
}

async fn stored(
    persist: &PersistHandle,
    subject: &DecisionSubject,
    at: DateTime<Utc>,
) -> Result<Vec<Vector>, PersistError> {
    let lesson = subject
        .trace
        .sources
        .iter()
        .find(|s| s.kind == "lesson")
        .and_then(|s| s.id.parse::<i64>().ok());
    crate::metrics::time_db("decision_reader_vectors", async {
        Ok(sqlx::query_as(include_str!("sql/reader_vectors.sql"))
            .bind(subject.operator_turn_id)
            .bind(subject.session_id)
            .bind(subject.trace.known_until.map_or(at, |until| until.min(at)))
            .bind(subject.request_id)
            .bind(lesson)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

fn supported(variant: &str) -> bool {
    matches!(
        variant,
        "turn_judge_stop_v1"
            | "turn_judge_stop_program_v1"
            | "turn_judge_v5"
            | "turn_judge_program_v3"
            | "correction_classifier_v3"
            | "correction_classifier_interjection_v3"
            | "supply_verdict_v6"
            | "supply_verdict_program_v2"
    )
}

fn projected(
    state: &Value,
    questions: &BTreeMap<String, Question>,
    rows: &[Vector],
) -> Option<Value> {
    let vector: Map<String, Value> = rows
        .iter()
        .filter_map(|row| project(state, row))
        .flatten()
        .collect();
    if vector.is_empty() {
        return None;
    }
    let mut numbers = Map::new();
    for key in questions.keys() {
        let mut own = features_of(key, state);
        let values = own.as_object_mut()?;
        if matches!(
            key.as_str(),
            "delivery"
                | "shipped_irreversibly"
                | "backed_by_a_check"
                | "reaction"
                | "finds_fault"
                | "corrects_prior_turn"
                | "interjection_kind"
                | "situation_met"
        ) && values.len() + vector.len() <= MOST_FEATURES
        {
            values.extend(vector.clone());
        }
        numbers.insert(key.clone(), own);
    }
    Some(Value::Object(numbers))
}

pub(crate) fn active(point: &str, variant: &str, questions: &BTreeMap<String, Question>) -> bool {
    supported(variant)
        && questions.keys().any(|axis| {
            served(point, variant, axis).is_some_and(|fit| {
                fit.model
                    .inputs
                    .iter()
                    .any(|input| input.name.starts_with(PREFIX))
            })
        })
}

fn eligible(decider: &Decider, variant: &str, subject: &DecisionSubject) -> bool {
    supported(variant)
        && decider.screen(subject).is_none()
        && subject.session_id.is_some()
        && subject.operator_turn_id.is_some()
        && matches!(
            decider.point,
            "turn_judge" | "correction_classifier" | "supply_verdict"
        )
}

pub(crate) async fn prepare(
    decider: &Decider,
    variant: &str,
    state: &mut Value,
    questions: &BTreeMap<String, Question>,
    subject: &mut DecisionSubject,
) -> Option<Instant> {
    if !eligible(decider, variant, subject) || !state.is_object() || questions.is_empty() {
        return None;
    }
    let start = Instant::now();
    let read = stored(decider.persist(), subject, Utc::now());
    let rows = tokio::time::timeout(BUDGET, read)
        .await
        .unwrap_or_else(|_| {
            tracing::debug!(point = decider.point, "decision_reader_vectors_timed_out");
            Ok(Vec::new())
        })
        .unwrap_or_else(|error| {
            tracing::warn!(point = decider.point, %error, "decision_reader_vectors_unavailable");
            Vec::new()
        });
    if let Some(features) = projected(state, questions, &rows)
        && start.elapsed() < BUDGET
    {
        state[OWN_NUMBERS] = features;
        subject.trace.encoder = Some(ENCODER.into());
    }
    Some(start)
}

#[cfg(test)]
#[path = "dialogue_tests.rs"]
mod tests;
