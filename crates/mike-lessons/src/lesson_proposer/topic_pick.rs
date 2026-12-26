use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};
use uuid::Uuid;

use super::topic_offer::{Offer, criterion, features, names, offers};
use crate::lesson_evidence::asking::{Item, NOTHING_DONE, about, lesson_source, with_features};
use crate::lesson_evidence::keys;
use crate::llm::decisions::env::{DecisionEnv, Pace, head_chars};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::trace::ItemEffect;
use crate::llm::decisions::{Question, record::DecisionSubject};
use crate::store::persistence::lessons::topics::{NearTopic, UntopicedLesson};
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const POINT: &str = "topic_assign";
pub const QUESTION_SET: &str = "topic_assign_v2";
pub const NEW_KEY: &str = "new";
pub const MIN_TOPIC: f64 = 0.5;
const GROUP: usize = 5;
const MAX_CALLS: usize = 6;
const TEXT_CHARS: usize = 500;
const CONSUMER: &str = "lesson_topic";

#[derive(Debug, Clone, PartialEq)]
pub struct ToFile<'a> {
    pub lesson: &'a UntopicedLesson,
    pub offered: Vec<Offer>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filed {
    pub ids: Vec<i64>,
    pub topics: Vec<String>,
    pub attempt_id: Option<Uuid>,
}

fn question_key(id: i64) -> String {
    format!("lesson_{id}")
}

pub fn questions(group: &[ToFile<'_>]) -> BTreeMap<String, Question> {
    group
        .iter()
        .map(|to_file| {
            let mut options: Vec<(&str, String)> = to_file
                .offered
                .iter()
                .map(|offer| (offer.topic.as_str(), criterion(offer)))
                .collect();
            options.push((
                NEW_KEY,
                "none of the existing topics covers the area of work this lesson concerns"
                    .to_owned(),
            ));
            let refs: Vec<(&str, &str)> = options.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let id = to_file.lesson.id;
            let asked = format!(
                "Which existing topic does lesson {id} belong to? A topic names an area of work, so that lessons about the same work share one topic."
            );
            (question_key(id), choice(&asked, &refs))
        })
        .collect()
}

pub fn state(group: &[ToFile<'_>]) -> Value {
    json!({
        "existing_topics": names(group.iter().map(|to_file| &to_file.offered)),
        "lessons": group
            .iter()
            .map(|to_file| json!({
                "id": to_file.lesson.id,
                "text": head_chars(&to_file.lesson.text, TEXT_CHARS),
            }))
            .collect::<Vec<_>>(),
    })
}

pub fn items(group: &[ToFile<'_>]) -> Vec<Item> {
    group
        .iter()
        .map(|to_file| {
            let lesson = to_file.lesson;
            Item::new(
                question_key(lesson.id),
                keys::lesson(lesson.id, lesson.revision),
            )
            .revision(lesson.revision)
            .group(keys::family(lesson.id))
            .features(features(&to_file.offered, NEW_KEY))
        })
        .collect()
}

pub fn compose(asked: &Asked, group: &[ToFile<'_>]) -> Vec<(i64, String, f64)> {
    if asked.failed() {
        return Vec::new();
    }
    group
        .iter()
        .filter_map(|to_file| {
            let id = to_file.lesson.id;
            let (topic, p) = asked.choice(&question_key(id))?;
            let known = to_file.offered.iter().any(|offer| offer.topic == topic);
            (known && p >= MIN_TOPIC).then(|| (id, topic.to_owned(), p))
        })
        .collect()
}

fn effects(
    asked: &Asked,
    group: &[ToFile<'_>],
    picked: &[(i64, String, f64)],
    in_force: bool,
) -> Vec<ItemEffect> {
    group
        .iter()
        .map(|to_file| {
            let id = to_file.lesson.id;
            let topic = picked
                .iter()
                .find(|(lesson, ..)| *lesson == id)
                .map(|(_, topic, _)| topic.as_str())
                .filter(|_| in_force);
            let action = if topic.is_some() {
                "filed"
            } else {
                NOTHING_DONE
            };
            let mut effect = ItemEffect::new(question_key(id), CONSUMER, action);
            let heard = in_force && asked.choice(&question_key(id)).is_some();
            effect.effective = heard.then(|| json!(topic.unwrap_or(NEW_KEY)));
            effect.destination = Some(format!("lesson:{id}"));
            effect
        })
        .collect()
}

pub fn with_offers<'a>(
    existing: &[String],
    batch: &'a [UntopicedLesson],
    near: &[NearTopic],
) -> Vec<ToFile<'a>> {
    let mut of_lesson: HashMap<i64, Vec<&NearTopic>> = HashMap::new();
    for topic in near {
        of_lesson.entry(topic.lesson_id).or_default().push(topic);
    }
    batch
        .iter()
        .map(|lesson| ToFile {
            lesson,
            offered: offers(
                existing,
                &lesson.text,
                of_lesson.get(&lesson.id).map_or(&[][..], Vec::as_slice),
            ),
        })
        .collect()
}

async fn near_topics(decider: &Decider, batch: &[UntopicedLesson]) -> Vec<NearTopic> {
    let ids: Vec<i64> = batch.iter().map(|lesson| lesson.id).collect();
    decider
        .persist()
        .lessons()
        .topics_of_near_lessons(&ids)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "topic_assign: near lessons unavailable; topics are offered by name");
            Vec::new()
        })
}

async fn ask(decider: &Decider, existing: usize, group: &[ToFile<'_>]) -> Asked {
    let items = items(group);
    let sources = group
        .iter()
        .map(|to_file| lesson_source(to_file.lesson.id, Some(to_file.lesson.revision)))
        .collect();
    let project_id = group.first().map(|to_file| to_file.lesson.project_id);
    let subject = DecisionSubject {
        project_id,
        ..DecisionSubject::default()
    };
    let mut subject = about(subject, None, &items, sources);
    let most = group.iter().map(|to_file| to_file.offered.len()).max();
    if most.is_some_and(|offered| offered < existing) {
        subject
            .trace
            .cut
            .push(format!("topics beyond the {} offered", most.unwrap_or(0)));
    }
    decider
        .ask(
            QUESTION_SET,
            with_features(state(group), &items),
            questions(group),
            subject,
            json!({ "min_topic": MIN_TOPIC }),
        )
        .await
}

pub async fn assign_to_existing(
    env: Option<&DecisionEnv>,
    existing: &[String],
    batch: &[UntopicedLesson],
) -> Vec<Filed> {
    let Some(decider) = env.and_then(|e| e.decider(POINT)) else {
        return Vec::new();
    };
    if existing.is_empty() || batch.is_empty() {
        return Vec::new();
    }
    let near = near_topics(&decider, batch).await;
    let to_file = with_offers(existing, batch, &near);
    let mut filed = Vec::new();
    let mut pace = Pace::new(MAX_CALLS);
    for group in to_file.chunks(GROUP) {
        if !pace.may_ask() {
            break;
        }
        let asked = ask(&decider, existing.len(), group).await;
        pace.spent(&asked);
        let picked = compose(&asked, group);
        let score = if picked.is_empty() {
            0.0
        } else {
            picked.iter().map(|(_, _, p)| p).sum::<f64>() / picked.len() as f64
        };
        let applied = if picked.is_empty() { "none" } else { "chosen" };
        let lesson_ids: Vec<i64> = picked.iter().map(|(id, _, _)| *id).collect();
        decider
            .mark_items(
                &asked,
                asked.composed(json!({ "score": score, "lesson_ids": lesson_ids })),
                applied,
                &effects(&asked, group, &picked, decider.applies()),
            )
            .await;
        if decider.applies() && !picked.is_empty() {
            let (ids, topics) = picked.into_iter().map(|(id, topic, _)| (id, topic)).unzip();
            filed.push(Filed {
                ids,
                topics,
                attempt_id: asked.attempt_id,
            });
        }
    }
    filed
}

#[cfg(test)]
#[path = "topic_pick_tests.rs"]
mod tests;
