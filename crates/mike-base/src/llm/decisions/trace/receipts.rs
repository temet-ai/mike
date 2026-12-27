use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};

use crate::store::persistence::{PersistError, PersistHandle};

pub(super) const CONFIRM_FALLBACK_LESSONS: &str = include_str!("sql/confirm_fallback_lessons.sql");

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Delivery {
    pub consumer: &'static str,
    pub destination: String,
    pub receipt: Option<String>,
    pub at: DateTime<Utc>,
    pub failure: Option<String>,
}

impl Delivery {
    pub fn arrived(
        consumer: &'static str,
        destination: impl Into<String>,
        receipt: impl Into<String>,
        at: DateTime<Utc>,
    ) -> Self {
        Self {
            consumer,
            destination: destination.into(),
            receipt: Some(receipt.into()),
            at,
            failure: None,
        }
    }

    pub fn failed(
        consumer: &'static str,
        destination: impl Into<String>,
        failure: impl Into<String>,
        at: DateTime<Utc>,
    ) -> Self {
        Self {
            consumer,
            destination: destination.into(),
            receipt: None,
            at,
            failure: Some(failure.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Observation {
    pub point: String,
    pub axis: String,
    pub item_key: String,
    pub state: Seen,
    pub value: Option<String>,
    pub writer: &'static str,
    pub source: &'static str,
    pub source_version: i32,
    pub source_key: String,
    pub assisted: bool,
    pub partial: bool,
    pub observed_at: DateTime<Utc>,
    pub available_at: DateTime<Utc>,
    pub detail: Value,
    pub withdrawn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Seen {
    Settled,
    Excluded,
    Unknown,
    Censored,
}

pub async fn confirm(
    persist: &PersistHandle,
    deliveries: &[Delivery],
) -> Result<u64, PersistError> {
    if deliveries.is_empty() {
        return Ok(0);
    }
    crate::metrics::time_db("decision_confirm_effects", async move {
        Ok(sqlx::query(include_str!("sql/confirm.sql"))
            .bind(json!(deliveries))
            .execute(persist.pool())
            .await?
            .rows_affected())
    })
    .await
}

pub async fn observe(
    persist: &PersistHandle,
    observations: &[Observation],
) -> Result<i64, PersistError> {
    if observations.is_empty() {
        return Ok(0);
    }
    crate::metrics::time_db("decision_observe", async move {
        Ok(sqlx::query_scalar("SELECT decisions.observe($1)")
            .bind(json!(observations))
            .fetch_one(persist.pool())
            .await?)
    })
    .await
}

pub async fn observe_lessons(persist: &PersistHandle) -> Result<i64, PersistError> {
    crate::metrics::time_db("decision_observe_lessons", async move {
        Ok(sqlx::query_scalar(include_str!("sql/observe_lessons.sql"))
            .fetch_one(persist.pool())
            .await?)
    })
    .await
}

pub async fn confirm_sent_lessons(persist: &PersistHandle) -> Result<u64, PersistError> {
    let named = crate::metrics::time_db("decision_confirm_lessons", async move {
        Ok::<_, PersistError>(
            sqlx::query(include_str!("sql/confirm_lessons.sql"))
                .execute(persist.pool())
                .await?
                .rows_affected(),
        )
    })
    .await?;
    Ok(named + confirm_fallback_lessons(persist).await?)
}

async fn confirm_fallback_lessons(persist: &PersistHandle) -> Result<u64, PersistError> {
    crate::metrics::time_db("decision_confirm_fallback_lessons", async move {
        Ok(sqlx::query(CONFIRM_FALLBACK_LESSONS)
            .execute(persist.pool())
            .await?
            .rows_affected())
    })
    .await
}
