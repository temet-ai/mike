use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::llm::decisions::DecisionStore;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    #[default]
    All,
    Wrong,
    Failed,
    Unlabelled,
}

impl Show {
    fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Wrong => "wrong",
            Self::Failed => "failed",
            Self::Unlabelled => "unlabelled",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RecordsQuery<'a> {
    pub point: &'a str,
    pub since: DateTime<Utc>,
    pub before: Option<i64>,
    pub show: Show,
    pub limit: i64,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct RecordLine {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub mode: String,
    pub question_set: String,
    pub model: String,
    pub outcome: String,
    pub error: Option<String>,
    pub applied: Option<String>,
    pub latency_ms: Option<i32>,
    pub answers: Option<Value>,
    pub session_uuid: Option<Uuid>,
    pub session_title: Option<String>,
    pub operator_turn_id: Option<i64>,
    pub request_id: Option<i64>,
    pub machine: Option<String>,
    pub proven: bool,
    pub label_right: Option<bool>,
    pub label_writer: Option<String>,
    pub label_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OldLabel {
    pub writer: String,
    pub source: String,
    pub right: bool,
    pub detail: Value,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct RecordFull {
    pub id: i64,
    pub point: String,
    pub at: DateTime<Utc>,
    pub mode: String,
    pub question_set: String,
    pub model_requested: String,
    pub served_model: Option<String>,
    pub outcome: String,
    pub error: Option<String>,
    pub latency_ms: Option<i32>,
    pub thresholds: Value,
    pub state: Value,
    pub questions: Value,
    pub answers: Option<Value>,
    pub composed: Option<Value>,
    pub applied: Option<String>,
    pub session_uuid: Option<Uuid>,
    pub session_title: Option<String>,
    pub operator_turn_id: Option<i64>,
    pub request_id: Option<i64>,
    pub message_uuid: Option<Uuid>,
    pub commit_sha: Option<String>,
    pub fleet_run_id: Option<i64>,
    pub seat: Option<String>,
    pub machine: Option<String>,
    pub text_held: Option<String>,
    pub labels: sqlx::types::Json<Vec<OldLabel>>,
}

impl DecisionStore<'_> {
    pub async fn records_of(
        &self,
        query: RecordsQuery<'_>,
    ) -> Result<Vec<RecordLine>, PersistError> {
        crate::metrics::time_db("decision_view_records", async move {
            Ok(sqlx::query_as(include_str!("sql/records.sql"))
                .bind(query.point)
                .bind(query.since)
                .bind(query.before)
                .bind(query.show.as_str())
                .bind(query.limit)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn whole_record(&self, id: i64) -> Result<Option<RecordFull>, PersistError> {
        crate::metrics::time_db("decision_view_record", async move {
            Ok(sqlx::query_as(include_str!("sql/record.sql"))
                .bind(id)
                .fetch_optional(self.0.pool())
                .await?)
        })
        .await
    }
}
