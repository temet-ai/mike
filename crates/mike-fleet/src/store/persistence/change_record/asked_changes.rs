use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::llm::decisions::learning::ExampleKey;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct AskedChange {
    pub change_event_id: i64,
    pub settled_at: DateTime<Utc>,
    pub edits_from: DateTime<Utc>,
    pub shells_from: DateTime<Utc>,
    pub changed_at: DateTime<Utc>,
    pub checkout: String,
    pub path: Option<String>,
    pub before_sha: Option<String>,
    pub after_sha: Option<String>,
    pub decided_at: Option<DateTime<Utc>>,
    pub offered: Option<Value>,
    pub features: Option<Value>,
    pub incumbent: Option<String>,
    pub has_a_write: bool,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct KeptLabel {
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub item_key: String,
    pub source: String,
    pub source_version: i32,
    pub source_key: String,
    pub session_id: Option<i64>,
}

impl KeptLabel {
    pub fn key(&self) -> ExampleKey {
        ExampleKey {
            point: self.point.clone(),
            variant: self.variant.clone(),
            axis: self.axis.clone(),
            item_key: self.item_key.clone(),
            source: self.source.clone(),
            source_version: self.source_version,
            source_key: self.source_key.clone(),
        }
    }
}

pub type ReadUpTo = (DateTime<Utc>, i64);

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn asked_changes(
        self,
        machine: Uuid,
        variant: &str,
        (after, after_id): ReadUpTo,
        until: DateTime<Utc>,
        most: i64,
    ) -> Result<Vec<AskedChange>, PersistError> {
        crate::metrics::time_db("change_record_asked_changes", async move {
            Ok(sqlx::query_as(include_str!("asked_changes.sql"))
                .bind(machine)
                .bind(after)
                .bind(after_id)
                .bind(until)
                .bind(most)
                .bind(variant)
                .fetch_all(self.background_pool())
                .await?)
        })
        .await
    }

    pub async fn ended_well(self, tool_use_id: i64) -> Result<bool, PersistError> {
        crate::metrics::time_db("change_record_ended_well", async move {
            Ok(sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM tools.results r
                                 WHERE r.tool_use_id = $1 AND r.is_error IS FALSE)",
            )
            .bind(tool_use_id)
            .fetch_one(self.background_pool())
            .await?)
        })
        .await
    }

    pub async fn ended_badly(self, tool_use_id: i64) -> Result<bool, PersistError> {
        crate::metrics::time_db("change_record_ended_badly", async move {
            Ok(sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM tools.results r
                                 WHERE r.tool_use_id = $1 AND r.is_error IS TRUE)",
            )
            .bind(tool_use_id)
            .fetch_one(self.background_pool())
            .await?)
        })
        .await
    }

    pub async fn kept_author_labels(
        self,
        items: &[String],
        sources: &[&str],
    ) -> Result<Vec<KeptLabel>, PersistError> {
        if items.is_empty() {
            return Ok(Vec::new());
        }
        crate::metrics::time_db("change_record_kept_author_labels", async move {
            Ok(sqlx::query_as(
                "SELECT e.point, e.variant, e.axis, e.item_key, e.source, e.source_version,
                        e.source_key, e.session_id
                   FROM decisions.learning_evidence e
                  WHERE e.point = 'change_author'
                    AND e.source = ANY($2)
                    AND e.item_key = ANY($1)",
            )
            .bind(items)
            .bind(sources)
            .fetch_all(self.background_pool())
            .await?)
        })
        .await
    }
}
