use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::topic_names::{alias_of, closest_first, features, is_a_topic_name};
use crate::lesson_evidence::asking::{Item, NOTHING_DONE, about, with_features};
use crate::lesson_evidence::keys;
use crate::llm::decisions::asked_for;
use crate::llm::decisions::env::{DecisionEnv, tail_chars};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::trace::{ByRule, ItemEffect, passed_over};
use crate::llm::decisions::{Answer, Question, record::DecisionSubject};
use crate::session_state::actors::{self, PEOPLE_SEATS_AND_CODEX, Policy};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const POINT: &str = "recall_topic";
pub static POLICY: Policy = Policy::new(POINT, PEOPLE_SEATS_AND_CODEX).skipping_ended();
pub const QUESTION_SET: &str = "recall_topic_v2";
pub const CONSUMER: &str = "recall_topics";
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

pub fn meant<'a>(asked: &'a Asked, key: &str, catalog: &[String]) -> Option<(&'a str, f64)> {
    asked
        .choice(key)
        .filter(|(chosen, p)| *p >= MIN_MAP && catalog.iter().any(|topic| topic == chosen))
}

pub fn compose(asked: &Asked, missing: &[String], catalog: &[String]) -> Vec<Mapping> {
    if asked.failed() {
        return Vec::new();
    }
    missing
        .iter()
        .enumerate()
        .filter_map(|(index, typed)| {
            let (chosen, probability) = meant(asked, &key(index), catalog)?;
            Some(Mapping {
                typed: typed.clone(),
                mapped: chosen.to_owned(),
                probability,
            })
        })
        .collect()
}

async fn catalog(persist: &PersistHandle, project_id: i64) -> Vec<String> {
    persist
        .lessons()
        .project_topics(project_id)
        .await
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy)]
pub struct NearMissContext<'a> {
    pub text: &'a str,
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

fn items(project_id: i64, missing: &[String], catalog: &[String], context: &str) -> Vec<Item> {
    missing
        .iter()
        .enumerate()
        .map(|(index, typed)| {
            Item::new(key(index), keys::recall(project_id, typed))
                .features(features(typed, catalog, context, NONE_KEY))
        })
        .collect()
}

fn effects(
    asked: &Asked,
    project_id: i64,
    missing: &[String],
    mappings: &[Mapping],
) -> Vec<ItemEffect> {
    missing
        .iter()
        .enumerate()
        .map(|(index, typed)| {
            let mapped = mappings.iter().find(|m| m.typed == *typed);
            let action = mapped.map_or(NOTHING_DONE, |_| "mapped");
            let mut effect = ItemEffect::new(key(index), CONSUMER, action);
            effect.effective = asked
                .choice(&key(index))
                .map(|_| json!(mapped.map_or(NONE_KEY, |m| m.mapped.as_str())));
            effect.destination = Some(keys::recall(project_id, typed));
            effect
        })
        .collect()
}

fn subject(project_id: i64, context: NearMissContext<'_>) -> DecisionSubject {
    DecisionSubject {
        session_id: context.session_id,
        project_id: Some(project_id),
        ..DecisionSubject::default()
    }
}

async fn by_name(
    decider: &Decider,
    project_id: i64,
    missing: &[String],
    catalog: &[String],
    context: NearMissContext<'_>,
) -> Vec<Mapping> {
    let renamed = decider
        .persist()
        .lessons()
        .renamed_topics(project_id)
        .await
        .unwrap_or_default();
    let found: Vec<Mapping> = missing
        .iter()
        .filter_map(|typed| {
            Some(Mapping {
                typed: typed.clone(),
                mapped: alias_of(typed, catalog, &renamed)?,
                probability: 1.0,
            })
        })
        .collect();
    if found.is_empty() || !decider.applies() {
        return found;
    }
    let typed: Vec<String> = found.iter().map(|m| m.typed.clone()).collect();
    let mapped: Vec<String> = found.iter().map(|m| m.mapped.clone()).collect();
    let items = items(project_id, &typed, &mapped, context.text);
    let answers = mapped
        .iter()
        .enumerate()
        .map(|(index, topic)| {
            let answer = Answer::Choice {
                choice: topic.clone(),
                probabilities: BTreeMap::from([(topic.clone(), 1.0)]),
                confidence: Some(1.0),
            };
            (key(index), answer)
        })
        .collect();
    let asked = decider.settled_by_rule(
        QUESTION_SET,
        &with_features(state(&typed, &mapped, context.text), &items),
        &questions(&typed, &mapped),
        &about(subject(project_id, context), None, &items, Vec::new()),
        ByRule {
            rule: "same_or_former_name",
            answers,
        },
    );
    decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": 1.0, "mapped_topics": mapped })),
            "chosen",
            &effects(&asked, project_id, &typed, &found),
        )
        .await;
    found
}

pub(super) async fn map_catalog(
    decider: &Decider,
    project_id: i64,
    missing: &[String],
    catalog: &[String],
    context: NearMissContext<'_>,
) -> Option<Vec<Mapping>> {
    let named: Vec<String> = missing
        .iter()
        .filter(|typed| is_a_topic_name(typed))
        .cloned()
        .collect();
    if named.len() < missing.len() {
        let left_out = missing.len() - named.len();
        passed_over(decider.persist(), POINT, "not_a_topic_name", left_out);
    }
    let known = by_name(decider, project_id, &named, catalog, context).await;
    let open: Vec<String> = named
        .into_iter()
        .filter(|typed| !known.iter().any(|m| m.typed == *typed))
        .collect();
    let mut mappings = if decider.applies() { known } else { Vec::new() };
    if !open.is_empty() {
        let offered = closest_first(catalog, &open, MAX_CATALOG);
        mappings.extend(ask_about(decider, project_id, &open, &offered, context).await?);
    }
    Some(mappings)
}

async fn ask_about(
    decider: &Decider,
    project_id: i64,
    missing: &[String],
    catalog: &[String],
    context: NearMissContext<'_>,
) -> Option<Vec<Mapping>> {
    let items = items(project_id, missing, catalog, context.text);
    let asked = decider
        .ask(
            QUESTION_SET,
            with_features(state(missing, catalog, context.text), &items),
            questions(missing, catalog),
            about(subject(project_id, context), None, &items, Vec::new()),
            json!({ "min_map": MIN_MAP }),
        )
        .await;
    asked_for::asked(decider.persist(), asked.attempt_id);
    let mappings = compose(&asked, missing, catalog);
    let score = mappings.iter().map(|m| m.probability).fold(0.0, f64::max);
    let applied = if mappings.is_empty() {
        "none"
    } else {
        "chosen"
    };
    let mapped: Vec<&str> = mappings.iter().map(|m| m.mapped.as_str()).collect();
    decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": score, "mapped_topics": mapped })),
            applied,
            &if decider.applies() {
                effects(&asked, project_id, missing, &mappings)
            } else {
                Vec::new()
            },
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
