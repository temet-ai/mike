use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::llm::decisions::env::{DecisionEnv, tail_chars};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::{Question, record::DecisionSubject};
use crate::session_state::actors::{self, PEOPLE_SEATS_AND_CODEX, Policy};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const POINT: &str = "recall_topic";
pub static POLICY: Policy = Policy::new(POINT, PEOPLE_SEATS_AND_CODEX).skipping_ended();
pub const QUESTION_SET: &str = "recall_topic_v1";
pub const NONE_KEY: &str = "none";
pub const MIN_MAP: f64 = 0.6;
pub(super) const MAX_TYPED: usize = 3;
pub(super) const MAX_CATALOG: usize = 60;
pub(super) const CONTEXT_CHARS: usize = 600;

#[derive(Debug, Clone, PartialEq)]
pub struct Mapping {
    pub typed: String,
    pub mapped: String,
    pub probability: f64,
}

fn key(index: usize) -> String {
    format!("typed_{index}")
}

pub fn questions(missing: &[String], catalog: &[String]) -> BTreeMap<String, Question> {
    let mut options: Vec<(&str, String)> = catalog
        .iter()
        .map(|topic| (topic.as_str(), format!("lessons filed under {topic}")))
        .collect();
    options.push((
        NONE_KEY,
        "no catalog topic covers the same area of work".to_owned(),
    ));
    let refs: Vec<(&str, &str)> = options.iter().map(|(k, v)| (*k, v.as_str())).collect();
    missing
        .iter()
        .enumerate()
        .map(|(index, typed)| {
            (
                key(index),
                choice(
                    &format!(
                        "The session asked to recall the topic \"{typed}\", which no lesson is filed under. Which catalog topic did it mean? Pick one only when it covers the same area of work."
                    ),
                    &refs,
                ),
            )
        })
        .collect()
}

pub fn state(missing: &[String], catalog: &[String], context: &str) -> Value {
    json!({
        "typed_topics": missing,
        "catalog_topics": catalog,
        "session_text_before_the_request": tail_chars(context, CONTEXT_CHARS),
    })
}

pub fn compose(asked: &Asked, missing: &[String], catalog: &[String]) -> Vec<Mapping> {
    if asked.failed() {
        return Vec::new();
    }
    missing
        .iter()
        .enumerate()
        .filter_map(|(index, typed)| {
            let (chosen, probability) = asked.choice(&key(index))?;
            let known = catalog.iter().any(|t| t == chosen);
            (known && probability >= MIN_MAP).then(|| Mapping {
                typed: typed.clone(),
                mapped: chosen.to_owned(),
                probability,
            })
        })
        .collect()
}

async fn catalog(persist: &PersistHandle, project_id: i64) -> Vec<String> {
    let mut topics = persist
        .lessons()
        .project_topics(project_id)
        .await
        .unwrap_or_default();
    topics.truncate(MAX_CATALOG);
    topics
}

#[derive(Debug, Clone, Copy)]
pub struct NearMissContext<'a> {
    pub text: &'a str,
    pub request_id: Option<i64>,
    pub session_id: Option<i64>,
}

pub async fn map_near_misses(
    env: Option<&DecisionEnv>,
    persist: &PersistHandle,
    project_id: i64,
    missing: &[String],
    context: NearMissContext<'_>,
) -> Vec<Mapping> {
    let Some(decider) = env.and_then(|e| e.decider(POINT)) else {
        return Vec::new();
    };
    let missing: Vec<String> = missing.iter().take(MAX_TYPED).cloned().collect();
    if missing.is_empty() {
        return Vec::new();
    }
    let catalog = catalog(persist, project_id).await;
    if catalog.is_empty() {
        return Vec::new();
    }
    if let Some(session_id) = context.session_id
        && !actors::calls::decide_current(persist, &POLICY, session_id)
            .await
            .acts()
    {
        return Vec::new();
    }
    map_catalog(&decider, project_id, &missing, &catalog, context)
        .await
        .unwrap_or_default()
}

pub(super) async fn map_catalog(
    decider: &Decider,
    project_id: i64,
    missing: &[String],
    catalog: &[String],
    context: NearMissContext<'_>,
) -> Option<Vec<Mapping>> {
    let asked = decider
        .ask(
            QUESTION_SET,
            state(missing, catalog, context.text),
            questions(missing, catalog),
            DecisionSubject {
                request_id: context.request_id,
                session_id: context.session_id,
                project_id: Some(project_id),
                ..DecisionSubject::default()
            },
            json!({ "min_map": MIN_MAP }),
        )
        .await;
    let mappings = compose(&asked, missing, catalog);
    let score = mappings.iter().map(|m| m.probability).fold(0.0, f64::max);
    let applied = if mappings.is_empty() {
        "none"
    } else {
        "chosen"
    };
    let mapped: Vec<&str> = mappings.iter().map(|m| m.mapped.as_str()).collect();
    decider
        .mark(
            &asked,
            asked.composed(json!({ "score": score, "mapped_topics": mapped })),
            applied,
        )
        .await;
    if asked.failed() {
        None
    } else if decider.applies() {
        Some(mappings)
    } else {
        Some(Vec::new())
    }
}

#[cfg(test)]
#[path = "topic_tests.rs"]
mod tests;
