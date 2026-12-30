use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use crate::llm::decisions::DecisionStore;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct ModelRun {
    pub id: i64,
    pub name: Option<String>,
    pub went: String,
    pub why: Option<String>,
    pub examples: Value,
    pub scores: Value,
    pub questions: Value,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: DateTime<Utc>,
    pub machine: Option<String>,
}

impl DecisionStore<'_> {
    pub async fn model_runs(&self, limit: i64) -> Result<Vec<ModelRun>, PersistError> {
        crate::metrics::time_db("decision_view_model_runs", async move {
            Ok(sqlx::query_as(include_str!("sql/model_runs.sql"))
                .bind(limit)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }
}
