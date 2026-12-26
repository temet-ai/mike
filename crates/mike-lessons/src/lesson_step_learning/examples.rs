use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use crate::llm::decisions::learning::text::{DIGEST, digest_of, made_from, origin_there};
use crate::llm::decisions::learning::{NewExample, SyncScope, Synced, axis_of};
use crate::llm::decisions::store;
use crate::reminders::supply_floor::POINT;
use crate::reminders::supply_floor::step::QUESTION_SET;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "lesson_step_receipt";
const SOURCE_VERSION: i32 = 1;
const LOOKBACK_DAYS: i64 = 45;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct GivenAtStep {
    pub session_id: i64,
    pub family: String,
    pub item_key: String,
    pub question_key: String,
    pub asked_at: DateTime<Utc>,
    pub available_at: DateTime<Utc>,
    pub applied: bool,
    pub acted: Option<String>,
    pub numbers: Option<Value>,
    pub source_key: String,
    pub lesson: Value,
    pub turn_id: Option<i64>,
    pub state: Value,
    pub questions: Value,
}

impl GivenAtStep {
    fn came_from(&self) -> Value {
        let turn = self.turn_id.map(|turn| origin_there("turn", turn));
        let rows = std::iter::once(self.lesson.clone()).chain(turn);
        made_from(
            json!({ DIGEST: digest_of(&self.state, &self.questions) }),
            rows,
        )
    }
}

pub fn example(given: &GivenAtStep) -> Option<NewExample> {
    let numbers = given.numbers.as_ref()?;
    let is_readable = numbers.as_object().is_some_and(|named| !named.is_empty());
    is_readable.then(|| NewExample {
        point: POINT.to_owned(),
        variant: QUESTION_SET.to_owned(),
        axis: axis_of(&given.question_key),
        item_key: given.item_key.clone(),
        group_key: given.family.clone(),
        session_id: Some(given.session_id),
        decided_at: given.asked_at,
        available_at: given.available_at,
        features: numbers.clone(),
        target: given.applied.to_string(),
        incumbent: given
            .acted
            .clone()
            .filter(|acted| ["true", "false"].contains(&acted.as_str())),
        ask: Some(given.came_from()),
        writer: "session".to_owned(),
        source: SOURCE.to_owned(),
        source_version: SOURCE_VERSION,
        source_key: given.source_key.clone(),
    })
}

async fn given_since(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<GivenAtStep>, PersistError> {
    crate::metrics::time_db("lessons_given_at_a_step", async move {
        Ok(sqlx::query_as(include_str!("given.sql"))
            .bind(since)
            .bind(POINT)
            .bind(QUESTION_SET)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn sync_lesson_step_examples(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let since = Utc::now() - Duration::days(LOOKBACK_DAYS);
    let given = given_since(persist, since).await?;
    let rows: Vec<NewExample> = given.iter().filter_map(example).collect();
    let scope = SyncScope {
        point: POINT.to_owned(),
        source: SOURCE.to_owned(),
        source_version: SOURCE_VERSION,
        since,
    };
    store(persist).sync_learning_examples(&scope, &rows).await
}

#[cfg(test)]
#[path = "examples_tests.rs"]
mod tests;
