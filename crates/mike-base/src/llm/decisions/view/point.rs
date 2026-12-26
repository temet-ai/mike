use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use super::summary::Newest;
use crate::llm::decisions::DecisionStore;
use crate::llm::decisions::moves::DecisionMove;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct VersionCalls {
    pub question_set: String,
    pub model: String,
    pub calls: i64,
    pub answered: i64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct MachineCalls {
    pub machine: String,
    pub model: String,
    pub calls: i64,
    pub answered: i64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Failure {
    pub outcome: String,
    pub error: Option<String>,
    pub count: i64,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct LabelSource {
    pub source: String,
    pub writer: String,
    pub whole_point: bool,
    pub right: i64,
    pub wrong: i64,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct QuestionSet {
    pub question_set: String,
    pub hash: String,
    pub last_at: DateTime<Utc>,
    pub record_id: i64,
    pub questions: Value,
    pub text_held: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct EarlierModel {
    pub model: String,
    pub calls: i64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct PromptTimes {
    pub machine: String,
    pub at_step: bool,
    pub prompts: i64,
    pub in_time: i64,
    pub half_reported: i64,
    pub skipped: i64,
    pub lessons_in_time: i64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub last_at: DateTime<Utc>,
}

impl DecisionStore<'_> {
    pub(super) async fn of_point<T>(
        &self,
        name: &'static str,
        sql: &'static str,
        point: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<T>, PersistError>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
    {
        crate::metrics::time_db(name, async move {
            Ok(sqlx::query_as(sql)
                .bind(point)
                .bind(since)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn calls_by_version(
        &self,
        point: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<VersionCalls>, PersistError> {
        let sql = include_str!("sql/versions.sql");
        self.of_point("decision_view_versions", sql, point, since)
            .await
    }

    pub async fn calls_by_machine(
        &self,
        point: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<MachineCalls>, PersistError> {
        let sql = include_str!("sql/machines.sql");
        self.of_point("decision_view_machines", sql, point, since)
            .await
    }

    pub async fn failures_of(
        &self,
        point: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<Failure>, PersistError> {
        let sql = include_str!("sql/failures.sql");
        self.of_point("decision_view_failures", sql, point, since)
            .await
    }

    pub async fn label_sources_of(
        &self,
        point: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<LabelSource>, PersistError> {
        let sql = include_str!("sql/label_sources.sql");
        self.of_point("decision_view_label_sources", sql, point, since)
            .await
    }

    pub async fn moves_of(&self, point: &str) -> Result<Vec<DecisionMove>, PersistError> {
        crate::metrics::time_db("decision_view_moves", async move {
            Ok(sqlx::query_as(include_str!("sql/moves.sql"))
                .bind(point)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn answering_since(
        &self,
        newest: &Newest,
    ) -> Result<Option<DateTime<Utc>>, PersistError> {
        crate::metrics::time_db("decision_view_since", async move {
            Ok(sqlx::query_scalar(include_str!("sql/since.sql"))
                .bind(&newest.point)
                .bind(&newest.question_set)
                .bind(&newest.model)
                .fetch_one(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn earlier_model(
        &self,
        newest: &Newest,
    ) -> Result<Option<EarlierModel>, PersistError> {
        crate::metrics::time_db("decision_view_earlier", async move {
            Ok(sqlx::query_as(include_str!("sql/earlier.sql"))
                .bind(&newest.point)
                .bind(&newest.model_requested)
                .fetch_optional(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn prompt_times(
        &self,
        since: DateTime<Utc>,
    ) -> Result<Vec<PromptTimes>, PersistError> {
        crate::metrics::time_db("decision_view_prompts", async move {
            Ok(sqlx::query_as(include_str!("sql/prompts.sql"))
                .bind(since)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn questions_of(
        &self,
        point: &str,
        variants: &[&str],
        since: DateTime<Utc>,
    ) -> Result<Vec<QuestionSet>, PersistError> {
        crate::metrics::time_db("decision_view_questions", async move {
            Ok(sqlx::query_as(include_str!("sql/questions.sql"))
                .bind(point)
                .bind(variants)
                .bind(since)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }
}
