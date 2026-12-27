use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use sqlx::types::Json;
use uuid::Uuid;

use super::judged_reports::{LaterCheck, ReportRow};
use crate::llm::decisions::learning::SyncScope;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ReportedStopRow {
    pub id: i64,
    pub stopped_at: DateTime<Utc>,
    pub session_id: i64,
    pub run_id: String,
    pub variant: String,
    pub state: Value,
    pub answers: Option<Value>,
    pub report_id: i64,
    pub reported_at: DateTime<Utc>,
    pub own_work_open: bool,
    pub a_check_ran: bool,
    pub files_changed: bool,
    pub answer_came: bool,
    pub question_left_open: Option<Uuid>,
    pub reply_came: bool,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct WokenTurnRow {
    pub message_uuid: Uuid,
    pub body: String,
    pub queued_at: DateTime<Utc>,
    pub session_id: i64,
    pub run_id: String,
    pub sender_seat: String,
    pub turn_id: i64,
    pub closed_at: DateTime<Utc>,
    pub tool_call_count: i64,
    pub other_mail: i64,
    pub commit_event: Option<i64>,
    pub committed_at: Option<DateTime<Utc>>,
    pub paths: Option<Vec<String>>,
    pub later_event: Option<i64>,
    pub later_at: Option<DateTime<Utc>>,
    pub later_paths: Option<Vec<String>>,
    pub sender_blocked: bool,
    pub state: Option<Value>,
    pub variant: Option<String>,
    pub answers: Option<Value>,
    pub task_files: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct StepOutcomeRow {
    pub request_id: i64,
    pub run_id: String,
    pub seat: String,
    pub session_id: i64,
    pub trigger: String,
    pub prompt: Option<String>,
    pub created_at: DateTime<Utc>,
    pub tools: Option<String>,
    pub seconds: Option<i64>,
    pub own_check_running: bool,
    pub commit_event: Option<i64>,
    pub committed_at: Option<DateTime<Utc>>,
    pub message_uuid: Option<Uuid>,
    pub told_at: Option<DateTime<Utc>>,
    pub awaited_check: Option<i64>,
    pub check_ended_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SessionCommitRow {
    pub session_id: i64,
    pub checkout: String,
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct AskedMessageRow {
    pub sha: String,
    pub state: Value,
    pub answers: Option<Value>,
    pub run_id: String,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ExceptionRow {
    pub id: i64,
    pub session_id: i64,
    pub path: String,
    pub rule_id: String,
    pub rule_says: String,
    pub line: i32,
    pub matched: String,
    pub reason: String,
    pub answered_at: DateTime<Utc>,
    pub by_operator: bool,
    pub outcome_at: Option<DateTime<Utc>>,
    pub fixed_id: Option<i64>,
    pub fixed_at: Option<DateTime<Utc>>,
    pub record_id: Option<i64>,
    pub state: Option<Value>,
    pub variant: Option<String>,
    pub answers: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct EarlierChecksRow {
    pub note_uuid: Uuid,
    pub run_id: String,
    pub decided_at: DateTime<Utc>,
    pub variant: String,
    pub state: Value,
    pub answers: Option<Value>,
    pub later: Json<Vec<LaterCheck>>,
}

impl From<EarlierChecksRow> for ReportRow {
    fn from(row: EarlierChecksRow) -> Self {
        Self {
            note_uuid: row.note_uuid,
            run_id: row.run_id,
            decided_at: row.decided_at,
            variant: row.variant,
            state: row.state,
            answers: row.answers,
            later: row.later,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CheckOnState {
    pub receipt: i64,
    pub command: String,
    pub exit: i32,
    pub at: DateTime<Utc>,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LandedInRun {
    pub at: DateTime<Utc>,
    pub by_the_task: bool,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct CheckedRemedyRow {
    pub event_id: i64,
    pub run_id: String,
    pub decided_at: DateTime<Utc>,
    pub problem_id: String,
    pub decision: String,
    pub named: String,
    pub other_remedies: i64,
    pub done_at: Option<DateTime<Utc>>,
    pub came_back: bool,
    pub landed: Json<Vec<LandedInRun>>,
    pub checks: Json<Vec<CheckOnState>>,
    pub state: Option<Value>,
    pub variant: Option<String>,
    pub answers: Option<Value>,
}

macro_rules! rows_since {
    ($name:ident, $row:ty, $metric:literal, $sql:literal) => {
        pub async fn $name(self, since: DateTime<Utc>) -> Result<Vec<$row>, PersistError> {
            crate::metrics::time_db($metric, async move {
                Ok(sqlx::query_as(include_str!($sql))
                    .bind(since)
                    .fetch_all(&self.pool)
                    .await?)
            })
            .await
        }
    };
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    rows_since!(
        stops_reported_since,
        ReportedStopRow,
        "learned_stops_reported",
        "learned_sql/stops_reported_since.sql"
    );
    rows_since!(
        woken_turns_since,
        WokenTurnRow,
        "learned_woken_turns",
        "learned_sql/woken_turns_since.sql"
    );
    rows_since!(
        steps_with_an_outcome_since,
        StepOutcomeRow,
        "learned_steps_with_an_outcome",
        "learned_sql/steps_with_an_outcome_since.sql"
    );
    rows_since!(
        commits_of_sessions_since,
        SessionCommitRow,
        "learned_commits_of_sessions",
        "learned_sql/commits_of_sessions_since.sql"
    );
    rows_since!(
        exceptions_settled_since,
        ExceptionRow,
        "learned_exceptions_settled",
        "learned_sql/exceptions_settled_since.sql"
    );
    rows_since!(
        checks_before_the_verdict_since,
        EarlierChecksRow,
        "learned_checks_before_the_verdict",
        "learned_sql/checks_before_the_verdict_since.sql"
    );
    rows_since!(
        remedies_of_a_check_since,
        CheckedRemedyRow,
        "learned_remedies_of_a_check",
        "learned_sql/remedies_of_a_check_since.sql"
    );

    pub async fn commit_messages_asked(
        self,
        shas: &[String],
        question_set: &str,
    ) -> Result<Vec<AskedMessageRow>, PersistError> {
        crate::metrics::time_db("learned_commit_messages_asked", async move {
            Ok(
                sqlx::query_as(include_str!("learned_sql/commit_messages_asked.sql"))
                    .bind(shas)
                    .bind(question_set)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn gate_failures_of(
        self,
        shas: &[String],
    ) -> Result<Vec<(String, String)>, PersistError> {
        crate::metrics::time_db("learned_gate_failures", async move {
            Ok(
                sqlx::query_as(include_str!("learned_sql/gate_failures_of.sql"))
                    .bind(shas)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn prompts_of_turns(self, turns: &[i64]) -> Result<Vec<(i64, String)>, PersistError> {
        crate::metrics::time_db("learned_prompts_of_turns", async move {
            Ok(
                sqlx::query_as(include_str!("learned_sql/prompts_of_turns.sql"))
                    .bind(turns)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn sessions_of_commits(
        self,
        since: DateTime<Utc>,
        shas: &[String],
    ) -> Result<Vec<(String, i64)>, PersistError> {
        crate::metrics::time_db("learned_sessions_of_commits", async move {
            Ok(
                sqlx::query_as(include_str!("learned_sql/sessions_of_commits.sql"))
                    .bind(since)
                    .bind(shas)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn checkouts_of_mike(self) -> Result<Vec<String>, PersistError> {
        crate::metrics::time_db("learned_checkouts_of_mike", async move {
            Ok(
                sqlx::query_scalar(include_str!("learned_sql/checkouts_of_mike.sql"))
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn learned_from(
        self,
        scope: &SyncScope,
        items: &[String],
    ) -> Result<Vec<(i64, String, String)>, PersistError> {
        crate::metrics::time_db("learned_from", async move {
            Ok(sqlx::query_as(include_str!("learned_sql/learned_from.sql"))
                .bind(&scope.point)
                .bind(&scope.source)
                .bind(scope.source_version)
                .bind(scope.since)
                .bind(items)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }

    pub async fn newest_learned(
        self,
        point: &str,
        source: &str,
    ) -> Result<Option<DateTime<Utc>>, PersistError> {
        crate::metrics::time_db("learned_newest", async move {
            Ok(
                sqlx::query_scalar(include_str!("learned_sql/newest_learned.sql"))
                    .bind(point)
                    .bind(source)
                    .fetch_one(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn withdraw_learned(self, examples: &[i64]) -> Result<u64, PersistError> {
        if examples.is_empty() {
            return Ok(0);
        }
        crate::metrics::time_db("learned_withdraw", async move {
            let withdrawn = sqlx::query(include_str!("learned_sql/withdraw_learned.sql"))
                .bind(examples)
                .execute(&self.pool)
                .await?;
            Ok(withdrawn.rows_affected())
        })
        .await
    }
}
