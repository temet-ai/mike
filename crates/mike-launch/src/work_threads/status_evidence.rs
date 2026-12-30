use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{Value, json};

use super::status_rules;
use super::status_suggest::{CONSUMER, DONE, PARKED_STATUS, questions_about, with_numbers};
use super::status_suggest::{FINISHED, PARKED, POINT, QUESTION_SET, facts, group_key, item_key};
use crate::llm::decisions::Question;
use crate::llm::decisions::learning::gather::earliest;
use crate::llm::decisions::learning::reading::THIS_QUESTION;
use crate::llm::decisions::learning::training_set::Example;
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, made_from};
use crate::store::persistence::work_threads::{ThreadIdentity, ThreadState};
use crate::store::persistence::{PersistError, PersistHandle};

pub const STATUS_WITH_STATE: &str = "status_with_state";
pub const STATUS_SET_LATER: &str = "status_set_later";
pub const WORK_CONTINUED: &str = "work_continued";
const VERSION: i32 = 1;
const LOOK_BACK_DAYS: i64 = 365;
const SAME_WORK_HOURS: i64 = 24;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct KeptState {
    #[sqlx(flatten)]
    pub thread: ThreadIdentity,
    pub kept: sqlx::types::Json<Kept>,
    pub ended_as: Option<String>,
    pub ended_later: bool,
    pub known_at: DateTime<Utc>,
    pub event: String,
    pub origins: sqlx::types::Json<Vec<Value>>,
    pub answered: sqlx::types::Json<BTreeMap<String, String>>,
}

impl KeptState {
    fn is_soon(&self) -> bool {
        self.known_at - self.kept.updated_at <= Duration::hours(SAME_WORK_HOURS)
    }

    fn source(&self) -> &'static str {
        match (&self.ended_as, self.ended_later) {
            (Some(_), false) => STATUS_WITH_STATE,
            (Some(_), true) => STATUS_SET_LATER,
            (None, _) => WORK_CONTINUED,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Kept {
    pub tldr: String,
    pub where_we_are: String,
    pub next_up: String,
    pub blockers: String,
    pub open_questions: String,
    pub updated_at: DateTime<Utc>,
}

impl Kept {
    fn state(&self) -> ThreadState {
        ThreadState {
            tldr: self.tldr.clone(),
            where_we_are: self.where_we_are.clone(),
            next_up: self.next_up.clone(),
            blockers: self.blockers.clone(),
            open_questions: self.open_questions.clone(),
            decisions: String::new(),
            files: Vec::new(),
            updated_at: self.updated_at,
        }
    }
}

pub fn targets(kept: &KeptState, work_is_left: bool) -> Vec<(&'static str, bool)> {
    let is_done = kept.ended_as.as_deref() == Some(DONE);
    if kept.ended_later && (!kept.is_soon() || (is_done && work_is_left)) {
        return Vec::new();
    }
    match kept.ended_as.as_deref() {
        Some(DONE) => vec![(FINISHED, true), (PARKED, false)],
        Some(PARKED_STATUS) => vec![(FINISHED, false), (PARKED, true)],
        Some(_) => Vec::new(),
        None if kept.is_soon() => vec![(FINISHED, false), (PARKED, false)],
        None => vec![(FINISHED, false)],
    }
}

fn examples_of(kept: &KeptState) -> Vec<NewExample> {
    let latest = kept.kept.state();
    let masked = ThreadIdentity {
        status: None,
        ..kept.thread.clone()
    };
    let shown = facts(&masked, &latest, latest.updated_at);
    let numbers = status_rules::numbers(&shown);
    let work_is_left = status_rules::held_back(DONE, &shown).is_some();
    let questions = questions_about(&shown);
    targets(kept, work_is_left)
        .into_iter()
        .filter(|(axis, _)| questions.contains_key(*axis))
        .map(|(axis, target)| NewExample {
            point: POINT.to_owned(),
            variant: QUESTION_SET.to_owned(),
            axis: axis.to_owned(),
            item_key: item_key(kept.thread.id, &latest),
            group_key: group_key(kept.thread.id),
            session_id: None,
            decided_at: latest.updated_at,
            available_at: kept.known_at.max(latest.updated_at),
            features: numbers.clone(),
            target: target.to_string(),
            incumbent: kept.answered.0.get(axis).cloned(),
            ask: Some(made_from(
                asked(&shown, &questions, axis),
                kept.origins.0.iter().cloned(),
            )),
            writer: "session".to_owned(),
            source: kept.source().to_owned(),
            source_version: VERSION,
            source_key: kept.event.clone(),
        })
        .collect()
}

fn asked(shown: &Value, questions: &BTreeMap<String, Question>, axis: &str) -> Value {
    json!({
        "state": with_numbers(shown, questions),
        "questions": questions,
        THIS_QUESTION: axis,
    })
}

async fn confirm_written(persist: &PersistHandle) -> Result<(), PersistError> {
    crate::metrics::time_db("thread_status_confirm", async {
        sqlx::query(
            "UPDATE decisions.effects e
                SET status = 'delivered', receipt = 'thread_log:' || l.id,
                    delivered_at = l.created_at, deliveries = e.deliveries + 1
               FROM work.thread_log l
              WHERE e.consumer = $1
                AND e.status = 'intended'
                AND e.destination = 'thread:' || l.thread_id || '/entry:' || l.ord
                AND l.kind = 'finding'",
        )
        .bind(CONSUMER)
        .execute(persist.background_pool())
        .await
    })
    .await?;
    Ok(())
}

async fn examples_since(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<NewExample>, PersistError> {
    let kept: Vec<KeptState> = crate::metrics::time_db("thread_status_evidence", async {
        sqlx::query_as(include_str!("status_evidence.sql"))
            .bind(since)
            .fetch_all(persist.background_pool())
            .await
    })
    .await?;
    Ok(kept.iter().flat_map(examples_of).collect())
}

pub async fn read_again(
    persist: &PersistHandle,
    wanted: &[Example],
) -> Result<Vec<NewExample>, PersistError> {
    match earliest(wanted, POINT) {
        Some(since) => examples_since(persist, since).await,
        None => Ok(Vec::new()),
    }
}

pub async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    confirm_written(persist).await?;
    let since = Utc::now() - Duration::days(LOOK_BACK_DAYS);
    let examples = examples_since(persist, since).await?;
    let store = crate::llm::decisions::store(persist);
    let mut synced = Synced::default();
    for source in [STATUS_WITH_STATE, STATUS_SET_LATER, WORK_CONTINUED] {
        let of_source: Vec<NewExample> = examples
            .iter()
            .filter(|example| example.source == source)
            .cloned()
            .collect();
        let scope = SyncScope {
            point: POINT.to_owned(),
            source: source.to_owned(),
            source_version: VERSION,
            since,
        };
        synced = synced.and(store.sync_learning_examples(&scope, &of_source).await?);
    }
    Ok(synced)
}

#[cfg(test)]
#[path = "status_evidence_tests.rs"]
mod tests;
