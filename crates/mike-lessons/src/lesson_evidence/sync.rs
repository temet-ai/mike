use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::postgres::PgRow;
use sqlx::types::Json;

use super::reviews::{
    AUTHORED_AUDIENCE, AUTHORED_TOPIC, DECLARED_REPLACEMENT, OPERATOR_AUDIENCE,
    OPERATOR_LESSON_REVIEW, OPERATOR_PLACEMENT, OPERATOR_RELATION, OPERATOR_RESTORED,
    OPERATOR_TOPIC, OPERATOR_TOPICS, RECALL_RETRY, RELATION_AXIS, TAGGED_TOPIC, VERSION,
};
use super::{authored_audience, keys, unasked};
use crate::lesson_proposer::relate::{NEIGHBOUR_MAX_DISTANCE, Relation};
use crate::lesson_proposer::relate_items::neighbour_items;
use crate::lesson_proposer::topic_offer::offers;
use crate::lesson_proposer::topic_pick::{self, NEW_KEY, ToFile};
use crate::lesson_proposer::{audience_pass, purpose_pick, relate_pick, shape_gate};
use crate::lesson_relations::{KIND_SUPERSEDES, decide as relation, items as relation_items};
use crate::llm::decisions::learning::example::options_in;
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, made_from, origin_read};
use crate::llm::decisions::proposal_queue::{self, list::DECISION_SOURCE};
use crate::llm::decisions::trace::{Delivery, confirm};
use crate::recall_injector::topic as recall;
use crate::store::persistence::lesson_relations::CandidateLessonPair;
use crate::store::persistence::lessons::topics::{NearTopic, UntopicedLesson};
use crate::store::persistence::lessons::write_time::NeighbourLesson;
use crate::store::persistence::{PersistError, PersistHandle};

const BLIND_CHECK: &str = "blind_check";
const LOOK_BACK: Duration = Duration::days(180);
const CONFIRM_BACK: Duration = Duration::days(3);
const RECENT_TAGS: Duration = Duration::days(10);

const POINTS: [&str; 8] = [
    shape_gate::POINT,
    audience_pass::POINT,
    topic_pick::POINT,
    purpose_pick::POINT,
    relation::POINT,
    relate_pick::POINT,
    proposal_queue::POINT,
    recall::POINT,
];

const OF_ASKED_ITEMS: [(&str, &str); 9] = [
    (shape_gate::POINT, OPERATOR_LESSON_REVIEW),
    (audience_pass::POINT, OPERATOR_AUDIENCE),
    (topic_pick::POINT, OPERATOR_TOPIC),
    (purpose_pick::POINT, OPERATOR_TOPICS),
    (relation::POINT, OPERATOR_RELATION),
    (relate_pick::POINT, OPERATOR_PLACEMENT),
    (relate_pick::POINT, OPERATOR_RESTORED),
    (proposal_queue::POINT, DECISION_SOURCE),
    (recall::POINT, RECALL_RETRY),
];

const CONSUMERS: [&str; 9] = [
    "lesson_topic",
    "lesson_audience",
    "lesson_placement",
    "lesson_shape_findings",
    "topic_merges",
    "lesson_relations",
    "lesson_write",
    "proposal_list",
    "recall_topics",
];

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct DecidedRow {
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub question_key: String,
    pub item_key: String,
    pub group_key: String,
    pub session_id: Option<i64>,
    pub decided_at: DateTime<Utc>,
    pub available_at: DateTime<Utc>,
    pub target: String,
    pub writer: String,
    pub source: String,
    pub source_version: i32,
    pub source_key: String,
    pub incumbent: Option<String>,
    pub features: Value,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct AuthoredRow {
    pub id: i64,
    pub revision: i32,
    pub project_id: i64,
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub session_id: Option<i64>,
    pub topic: String,
    pub writer: String,
    pub source: String,
    pub source_version: i32,
    pub source_key: String,
    pub item_key: String,
    pub available_at: DateTime<Utc>,
    pub group_key: String,
    pub near: Json<Vec<NearTopic>>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DeclaredRow {
    pub newer: i64,
    pub newer_at: DateTime<Utc>,
    pub newer_text: String,
    pub older: i64,
    pub older_at: DateTime<Utc>,
    pub older_text: String,
    pub distance: f64,
    pub older_source: String,
    pub olders: i64,
    pub session_id: Option<i64>,
    pub target: String,
    pub writer: String,
    pub source: String,
    pub source_version: i32,
    pub source_key: String,
    pub item_key: String,
    pub available_at: DateTime<Utc>,
    pub group_key: String,
    pub origins: Json<Vec<Value>>,
}

pub fn of_decided(row: &DecidedRow) -> Option<NewExample> {
    let features = row.features.get(&row.question_key)?;
    let named = features.as_object().filter(|named| !named.is_empty())?;
    let options = options_in(named.keys());
    if !options.is_empty() && !options.contains(row.target.as_str()) {
        return None;
    }
    Some(NewExample {
        point: row.point.clone(),
        variant: row.variant.clone(),
        axis: row.axis.clone(),
        item_key: row.item_key.clone(),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.decided_at,
        available_at: row.available_at,
        features: features.clone(),
        target: row.target.clone(),
        incumbent: row.incumbent.clone(),
        ask: None,
        writer: row.writer.clone(),
        source: row.source.clone(),
        source_version: row.source_version,
        source_key: row.source_key.clone(),
    })
}

fn topic_then(row: &AuthoredRow, existing: &[String], offered: &[String]) -> Option<String> {
    let was_chosen = existing.contains(&row.topic) && row.topic != NEW_KEY;
    (was_chosen && !row.topic.contains('/') && offered.contains(&row.topic))
        .then(|| row.topic.clone())
}

pub fn of_authored(row: &AuthoredRow) -> Option<NewExample> {
    let existing: Vec<String> = row.near.iter().map(|n| n.topic.clone()).collect();
    let near: Vec<&NearTopic> = row.near.iter().collect();
    let lesson = UntopicedLesson {
        id: row.id,
        revision: row.revision,
        project_id: row.project_id,
        text: row.text.clone(),
    };
    let to_file = ToFile {
        lesson: &lesson,
        offered: offers(&existing, &lesson.text, &near),
    };
    let offered: Vec<String> = to_file.offered.iter().map(|o| o.topic.clone()).collect();
    let target = topic_then(row, &existing, &offered)?;
    let group = [to_file];
    let item = topic_pick::items(&group).into_iter().next()?;
    Some(NewExample {
        point: topic_pick::POINT.to_owned(),
        variant: topic_pick::QUESTION_SET.to_owned(),
        axis: super::reviews::LESSON_AXIS.to_owned(),
        item_key: row.item_key.clone(),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.created_at,
        available_at: row.available_at,
        features: Value::Object(item.features),
        target,
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": topic_pick::state(&group),
                "questions": topic_pick::questions(&group),
            }),
            [origin_read("lesson", row.id, &row.text)],
        )),
        writer: row.writer.clone(),
        source: row.source.clone(),
        source_version: row.source_version,
        source_key: row.source_key.clone(),
    })
}

pub fn of_declared(row: &DeclaredRow) -> Option<NewExample> {
    let pair = CandidateLessonPair {
        lesson_a_id: row.older,
        lesson_a_text: row.older_text.clone(),
        lesson_a_created_at: row.older_at,
        lesson_b_id: row.newer,
        lesson_b_text: row.newer_text.clone(),
        lesson_b_created_at: row.newer_at,
        distance: row.distance,
    };
    let cite = relation::cite_of(&pair);
    if relation::newer_first(&pair) != (row.newer, row.older)
        || relation::too_far(&pair, cite.as_ref())
        || relation::settled_by_the_text(&pair, cite.as_ref()).is_some()
    {
        return None;
    }
    let item = relation_items::items(&pair, cite.as_ref())
        .into_iter()
        .next()?;
    Some(NewExample {
        point: relation::POINT.to_owned(),
        variant: relation::QUESTION_SET.to_owned(),
        axis: relation::RELATION_KEY.to_owned(),
        item_key: row.item_key.clone(),
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.newer_at,
        available_at: row.available_at,
        features: Value::Object(item.features),
        target: row.target.clone(),
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": relation::state(&pair, cite.as_ref()),
                "questions": relation::questions(&pair, cite.as_ref()),
            }),
            row.origins.0.iter().cloned(),
        )),
        writer: row.writer.clone(),
        source: row.source.clone(),
        source_version: row.source_version,
        source_key: row.source_key.clone(),
    })
}

pub fn of_declared_neighbour(row: &DeclaredRow) -> Option<NewExample> {
    let neighbour = NeighbourLesson {
        id: row.older,
        text: row.older_text.clone(),
        distance: row.distance as f32,
        source: row.older_source.clone(),
        created_at: row.older_at,
        source_turn_id: None,
        session_id: None,
    };
    let stored = std::slice::from_ref(&neighbour);
    let names_only_this_one = row.target == KIND_SUPERSEDES && row.olders == 1;
    if !names_only_this_one
        || row.older_at >= row.newer_at
        || neighbour.distance > NEIGHBOUR_MAX_DISTANCE
        || relate_pick::repeated_lesson(&row.newer_text, stored).is_some()
    {
        return None;
    }
    let proposal = keys::lesson(row.newer, 1);
    let item = neighbour_items(&proposal, &row.newer_text, stored)
        .into_iter()
        .next()?;
    let mut questions = relate_pick::questions(stored, &[]);
    questions.retain(|key, _| *key == item.question_key);
    Some(NewExample {
        point: relate_pick::POINT.to_owned(),
        variant: relate_pick::RELATE_SET.to_owned(),
        axis: RELATION_AXIS.to_owned(),
        item_key: item.item_key,
        group_key: row.group_key.clone(),
        session_id: row.session_id,
        decided_at: row.newer_at,
        available_at: row.available_at,
        features: Value::Object(item.features),
        target: Relation::Update.code().to_owned(),
        incumbent: None,
        ask: Some(made_from(
            json!({
                "state": relate_pick::state(&row.newer_text, stored, &[]),
                "questions": questions,
            }),
            row.origins.0.iter().cloned(),
        )),
        writer: row.writer.clone(),
        source: row.source.clone(),
        source_version: row.source_version,
        source_key: row.source_key.clone(),
    })
}

pub(super) async fn rows<R>(
    persist: &PersistHandle,
    sql: &'static str,
    since: DateTime<Utc>,
) -> Result<Vec<R>, PersistError>
where
    R: for<'r> sqlx::FromRow<'r, PgRow> + Send + Unpin,
{
    crate::metrics::time_db("lesson_evidence_rows", async move {
        Ok(sqlx::query_as::<_, R>(sql)
            .bind(since)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn written(
    persist: &PersistHandle,
    sql: &'static str,
    since: DateTime<Utc>,
) -> Result<i64, PersistError> {
    crate::metrics::time_db("lesson_evidence_recover", async move {
        Ok(sqlx::query_scalar(sql)
            .bind(since)
            .fetch_one(persist.pool())
            .await?)
    })
    .await
}

pub(super) async fn stored(
    persist: &PersistHandle,
    (point, source): (&str, &str),
    found: &[NewExample],
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let of_source: Vec<NewExample> = found
        .iter()
        .filter(|example| example.point == point && example.source == source)
        .cloned()
        .collect();
    let scope = SyncScope {
        point: point.to_owned(),
        source: source.to_owned(),
        source_version: VERSION,
        since,
    };
    crate::llm::decisions::store(persist)
        .sync_learning_examples(&scope, &of_source)
        .await
}

async fn asked_items(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let mut sources: Vec<(&str, &str)> = OF_ASKED_ITEMS.to_vec();
    sources.extend(POINTS.map(|point| (point, BLIND_CHECK)));
    let names: Vec<String> = sources.iter().map(|(_, name)| (*name).to_owned()).collect();
    let points: Vec<String> = POINTS.map(str::to_owned).to_vec();
    let decided: Vec<DecidedRow> = crate::metrics::time_db("lesson_evidence_decided", async move {
        Ok::<_, PersistError>(
            sqlx::query_as(include_str!("sql/decided.sql"))
                .bind(since)
                .bind(points)
                .bind(names)
                .fetch_all(persist.pool())
                .await?,
        )
    })
    .await?;
    let found: Vec<NewExample> = decided.iter().filter_map(of_decided).collect();
    let mut synced = Synced::default();
    for source in sources {
        synced = synced.and(stored(persist, source, &found, since).await?);
    }
    Ok(synced)
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Arrived {
    consumer: String,
    destination: String,
    receipt: String,
    at: DateTime<Utc>,
}

pub async fn confirm_effects(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<u64, PersistError> {
    let arrived: Vec<Arrived> = rows(persist, include_str!("sql/arrived.sql"), since).await?;
    let names: BTreeMap<&str, &'static str> = CONSUMERS.map(|name| (name, name)).into();
    let deliveries: Vec<Delivery> = arrived
        .into_iter()
        .filter_map(|a| {
            let consumer = names.get(a.consumer.as_str())?;
            Some(Delivery::arrived(consumer, a.destination, a.receipt, a.at))
        })
        .collect();
    confirm(persist, &deliveries).await
}

pub async fn recover_evidence(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<i64, PersistError> {
    let authored = written(persist, include_str!("sql/recover_authored.sql"), since).await?;
    let used = written(persist, include_str!("sql/used_unattended.sql"), since).await?;
    Ok(authored + used)
}

async fn authored_rows(
    persist: &PersistHandle,
    source: &str,
    since: DateTime<Utc>,
) -> Result<Vec<AuthoredRow>, PersistError> {
    crate::metrics::time_db("lesson_topics_of_authors", async {
        Ok(sqlx::query_as(include_str!("sql/authored_topics.sql"))
            .bind(since)
            .bind(source)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn topics_of(
    persist: &PersistHandle,
    source: &'static str,
    since: DateTime<Utc>,
) -> Result<Synced, PersistError> {
    let authored = authored_rows(persist, source, since).await?;
    let found: Vec<NewExample> = authored.iter().filter_map(of_authored).collect();
    stored(persist, (topic_pick::POINT, source), &found, since).await
}

async fn is_known(
    persist: &PersistHandle,
    point: &str,
    source: &str,
) -> Result<bool, PersistError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM decisions.learning_examples
                         WHERE point = $1 AND source = $2 AND source_version = $3)",
    )
    .bind(point)
    .bind(source)
    .bind(VERSION)
    .fetch_one(persist.pool())
    .await?)
}

pub async fn sync_lesson_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let now = Utc::now();
    let since = now - LOOK_BACK;
    recover_evidence(persist, since).await?;
    confirm_effects(persist, now - CONFIRM_BACK).await?;
    let mut synced = topics_of(persist, AUTHORED_TOPIC, since).await?;
    let tags_since = if is_known(persist, topic_pick::POINT, TAGGED_TOPIC).await? {
        now - RECENT_TAGS
    } else {
        since
    };
    synced = synced.and(topics_of(persist, TAGGED_TOPIC, tags_since).await?);
    let stated = authored_audience::examples(persist, since).await?;
    let source = (audience_pass::POINT, AUTHORED_AUDIENCE);
    synced = synced.and(stored(persist, source, &stated, since).await?);
    let declared: Vec<DeclaredRow> = rows(
        persist,
        include_str!("sql/declared_replacements.sql"),
        since,
    )
    .await?;
    let found: Vec<NewExample> = declared.iter().filter_map(of_declared).collect();
    let source = (relation::POINT, DECLARED_REPLACEMENT);
    synced = synced.and(stored(persist, source, &found, since).await?);
    let found: Vec<NewExample> = declared.iter().filter_map(of_declared_neighbour).collect();
    let source = (relate_pick::POINT, DECLARED_REPLACEMENT);
    synced = synced.and(stored(persist, source, &found, since).await?);
    synced = synced.and(unasked::sync(persist, since).await?);
    Ok(synced.and(asked_items(persist, since).await?))
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "topics_db_tests.rs"]
mod topics_db_tests;

#[cfg(test)]
#[path = "drawn_check_db_tests.rs"]
mod drawn_check_db_tests;
