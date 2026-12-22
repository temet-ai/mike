use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::types::Json;
use uuid::Uuid;

use crate::store::persistence::PersistError;

const THREAD: &str = include_str!("sql/triage/thread.sql");
const KEPT: &str = include_str!("sql/engineer/thread_kept.sql");
const KEEP: &str = include_str!("sql/engineer/thread_keep.sql");
const DROP: &str = include_str!("sql/engineer/thread_drop.sql");
const EXPIRE: &str = include_str!("sql/engineer/thread_expire.sql");
const RESUME_LOST: &str = include_str!("sql/engineer/resume_lost.sql");

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct AcceptedFinding {
    pub(crate) id: i64,
    pub(crate) created_at: DateTime<Utc>,
    pub(crate) problem_id: i64,
    pub(crate) symptom: String,
    pub(crate) suspected_cause: String,
    pub(crate) confirmed_cause: Option<String>,
    pub(crate) cause_established: bool,
    pub(crate) owning_part: Option<String>,
    pub(crate) kind: String,
    pub(crate) remedy: String,
    pub(crate) evidence: Value,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct OpenQuestion {
    pub(crate) id: i64,
    pub(crate) question: String,
    pub(crate) created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OwnFollowup {
    pub(crate) id: i64,
    pub(crate) kind: String,
    pub(crate) state: String,
    pub(crate) issue_number: Option<i32>,
    pub(crate) title: Option<String>,
    pub(crate) body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct RefusedOutput {
    pub(crate) run: i64,
    pub(crate) why: Option<String>,
    pub(crate) output: String,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub(crate) struct CauseThread {
    pub(crate) cause_id: i64,
    pub(crate) last: Option<Json<AcceptedFinding>>,
    pub(crate) earlier: Json<Vec<Value>>,
    pub(crate) earlier_total: i64,
    pub(crate) questions: Json<Vec<OpenQuestion>>,
    pub(crate) ruled_out: Json<Vec<Value>>,
    pub(crate) repairs: Json<Vec<Value>>,
    pub(crate) followups: Json<Vec<OwnFollowup>>,
    pub(crate) news: Json<Vec<Value>>,
    pub(crate) attempts: Json<Vec<Value>>,
    pub(crate) refused: Option<Json<RefusedOutput>>,
    pub(crate) problems: Json<Vec<Value>>,
    pub(crate) problems_total: i64,
}

impl CauseThread {
    #[cfg(test)]
    pub(crate) fn empty(cause_id: i64) -> Self {
        Self {
            cause_id,
            last: None,
            earlier: Json(Vec::new()),
            earlier_total: 0,
            questions: Json(Vec::new()),
            ruled_out: Json(Vec::new()),
            repairs: Json(Vec::new()),
            followups: Json(Vec::new()),
            news: Json(Vec::new()),
            attempts: Json(Vec::new()),
            refused: None,
            problems: Json(Vec::new()),
            problems_total: 0,
        }
    }

    pub(crate) fn last_finding(&self) -> Option<i64> {
        self.last.as_ref().map(|last| last.id)
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub(crate) struct ProviderThread {
    pub(crate) finding_id: i64,
    pub(crate) purpose: String,
    pub(crate) machine_uuid: Uuid,
    pub(crate) session_uuid: Uuid,
    pub(crate) program: String,
    pub(crate) model: String,
    pub(crate) context_tokens: i64,
    pub(crate) total_usd: Option<f64>,
    pub(crate) sha256: String,
    pub(crate) last_request_at: DateTime<Utc>,
    #[sqlx(default)]
    pub(crate) drop_reason: Option<String>,
    #[sqlx(default)]
    pub(crate) cause_changed: bool,
}

impl crate::store::persistence::wright_repo::WrightDb<'_> {
    pub(crate) async fn wright_cause_thread(
        self,
        cause_id: i64,
    ) -> Result<CauseThread, PersistError> {
        Ok(
            sqlx::query_as(THREAD) // grader-allow: runtime include_str! query, as the Wright persistence is written
                .bind(cause_id)
                .fetch_one(self.pool())
                .await?,
        )
    }

    pub(crate) async fn wright_cause_of(
        self,
        problem_id: i64,
    ) -> Result<Option<i64>, PersistError> {
        let cause: Option<Option<i64>> =
            sqlx::query_scalar("SELECT cause_id FROM wright.problems WHERE id = $1")
                .bind(problem_id)
                .fetch_optional(self.pool())
                .await?;
        Ok(cause.flatten())
    }

    pub(crate) async fn wright_provider_thread(
        self,
        finding_id: i64,
    ) -> Result<Option<ProviderThread>, PersistError> {
        Ok(
            sqlx::query_as(KEPT) // grader-allow: runtime include_str! query, as the Wright persistence is written
                .bind(finding_id)
                .fetch_optional(self.pool())
                .await?,
        )
    }

    pub(crate) async fn keep_wright_provider_thread(
        self,
        thread: &ProviderThread,
    ) -> Result<(), PersistError> {
        sqlx::query(KEEP) // grader-allow: runtime include_str! query, as the Wright persistence is written
            .bind(thread.finding_id)
            .bind(&thread.purpose)
            .bind(thread.machine_uuid)
            .bind(thread.session_uuid)
            .bind(&thread.program)
            .bind(&thread.model)
            .bind(thread.context_tokens)
            .bind(thread.total_usd)
            .bind(&thread.sha256)
            .bind(thread.last_request_at)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub(crate) async fn drop_wright_provider_thread(
        self,
        finding_id: i64,
        reason: &str,
    ) -> Result<(), PersistError> {
        sqlx::query(DROP) // grader-allow: runtime include_str! query, as the Wright persistence is written
            .bind(finding_id)
            .bind(reason)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    pub(crate) async fn expire_wright_provider_threads(
        self,
        machine: Uuid,
        older_than_secs: f64,
    ) -> Result<u64, PersistError> {
        Ok(
            sqlx::query(EXPIRE) // grader-allow: runtime include_str! query, as the Wright persistence is written
                .bind(machine)
                .bind(older_than_secs)
                .execute(self.pool())
                .await?
                .rows_affected(),
        )
    }

    pub(crate) async fn forget_wright_resume(self, run_id: i64) -> Result<(), PersistError> {
        sqlx::query(RESUME_LOST) // grader-allow: runtime include_str! query, as the Wright persistence is written
            .bind(run_id)
            .execute(self.pool())
            .await?;
        Ok(())
    }
}
