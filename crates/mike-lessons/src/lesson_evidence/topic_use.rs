use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::types::Json;

use super::keys;
use super::reviews::{CANDIDATE_AXIS, SESSION, VERSION};
use crate::lesson_proposer::purpose::{Known, NEAR_IN_MEANING, shares_a_word};
use crate::lesson_proposer::purpose_pick::{self, SAMPLE_LESSONS, first_line};
use crate::lesson_proposer::topic_pairs::{Samples, items, same_name};
use crate::llm::decisions::learning::text::ORIGINS;
use crate::llm::decisions::learning::{NewExample, made_from};
use crate::store::persistence::lessons::placement::SkillPurpose;
use crate::store::persistence::lessons::topic_merges::NearTopicPair;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Sample {
    pub id: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct TopicsUsed {
    pub source: String,
    pub same: bool,
    pub project_id: i64,
    pub one_topic: String,
    pub other_topic: String,
    pub one: i64,
    pub other: i64,
    pub session_id: Option<i64>,
    pub at: DateTime<Utc>,
    pub group_key: String,
    pub one_lessons: i64,
    pub other_lessons: i64,
    pub one_samples: Json<Vec<Sample>>,
    pub other_samples: Json<Vec<Sample>>,
    pub one_shipped: bool,
    pub other_shipped: bool,
    pub distance: Option<f64>,
    pub origins: Json<Vec<Value>>,
}

impl TopicsUsed {
    fn purposes(&self) -> (SkillPurpose, SkillPurpose) {
        let purpose = |topic: &str, lessons, shipped| SkillPurpose {
            project_id: self.project_id,
            topic: topic.to_owned(),
            lessons,
            shipped,
        };
        (
            purpose(&self.one_topic, self.one_lessons, self.one_shipped),
            purpose(&self.other_topic, self.other_lessons, self.other_shipped),
        )
    }

    fn samples(&self) -> Samples {
        let lines = |samples: &[Sample]| -> Vec<String> {
            samples.iter().map(|s| first_line(&s.text)).collect()
        };
        Samples::from([
            (
                (self.project_id, self.one_topic.clone()),
                lines(&self.one_samples.0),
            ),
            (
                (self.project_id, self.other_topic.clone()),
                lines(&self.other_samples.0),
            ),
        ])
    }

    fn known(&self) -> Known {
        let near = self
            .distance
            .filter(|distance| *distance <= NEAR_IN_MEANING)
            .map(|distance| NearTopicPair {
                project_id: self.project_id,
                one: self.one_topic.clone(),
                other: self.other_topic.clone(),
                distance,
            });
        Known {
            near: near.into_iter().collect(),
            ..Known::default()
        }
    }
}

fn survives(one: &SkillPurpose, other: &SkillPurpose) -> bool {
    let rank = |p: &SkillPurpose| (p.shipped, p.lessons);
    rank(one) > rank(other) || (rank(one) == rank(other) && one.topic < other.topic)
}

pub fn of_topics_used(row: &TopicsUsed) -> Option<NewExample> {
    let (one, other) = row.purposes();
    let known = row.known();
    let would_be_asked = !known.near.is_empty() || shares_a_word(&one.topic, &other.topic);
    if !would_be_asked || same_name(&one, &other) {
        return None;
    }
    let (candidate, topic) = if survives(&one, &other) {
        (one, other)
    } else {
        (other, one)
    };
    let samples = row.samples();
    let candidates = [&candidate];
    let item = items(&known, (&topic, &samples), &candidates)
        .into_iter()
        .next()?;
    Some(NewExample {
        point: purpose_pick::POINT.to_owned(),
        variant: purpose_pick::QUESTION_SET.to_owned(),
        axis: CANDIDATE_AXIS.to_owned(),
        item_key: item.item_key,
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.at,
        available_at: row.at,
        features: Value::Object(item.features),
        target: row.same.to_string(),
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": purpose_pick::state(&topic, &candidates, &samples),
                "questions": purpose_pick::questions(candidates.len()),
            }),
            row.origins.0.iter().cloned(),
        )),
        writer: SESSION.to_owned(),
        source: row.source.clone(),
        source_version: VERSION,
        source_key: keys::pair(row.other, row.one),
    })
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct AskedTopics {
    pub item_key: String,
    pub decided_at: DateTime<Utc>,
    pub incumbent: Option<String>,
    pub features: Value,
}

pub fn as_asked(example: NewExample, asked: &AskedTopics) -> NewExample {
    let origins = example.ask.as_ref().and_then(|ask| ask[ORIGINS].as_array());
    let origins = origins.cloned().unwrap_or_default();
    NewExample {
        decided_at: asked.decided_at,
        features: asked.features.clone(),
        incumbent: asked.incumbent.clone(),
        ask: Some(made_from(json!({}), origins)),
        ..example
    }
}

async fn asked_about(
    persist: &PersistHandle,
    examples: &[NewExample],
) -> Result<HashMap<String, AskedTopics>, PersistError> {
    let keys: Vec<&str> = examples.iter().map(|e| e.item_key.as_str()).collect();
    let asked: Vec<AskedTopics> = crate::metrics::time_db("topics_asked_about", async move {
        Ok::<_, PersistError>(
            sqlx::query_as(include_str!("sql/asked_topics.sql"))
                .bind(keys)
                .bind(purpose_pick::QUESTION_SET)
                .fetch_all(persist.pool())
                .await?,
        )
    })
    .await?;
    Ok(asked
        .into_iter()
        .map(|asked| (asked.item_key.clone(), asked))
        .collect())
}

pub async fn examples(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let samples = i64::try_from(SAMPLE_LESSONS).unwrap_or(i64::MAX);
    let used: Vec<TopicsUsed> = crate::metrics::time_db("topics_of_authors_used", async move {
        Ok::<_, PersistError>(
            sqlx::query_as(include_str!("sql/topics_used.sql"))
                .bind(since)
                .bind(samples)
                .fetch_all(persist.pool())
                .await?,
        )
    })
    .await?;
    let found: Vec<NewExample> = used.iter().filter_map(of_topics_used).collect();
    let asked = asked_about(persist, &found).await?;
    Ok(found
        .into_iter()
        .map(|example| match asked.get(&example.item_key) {
            Some(asked) => as_asked(example, asked),
            None => example,
        })
        .collect())
}

#[cfg(test)]
#[path = "topic_use_tests.rs"]
mod tests;
