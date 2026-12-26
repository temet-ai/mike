use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::checks::TreeCheckRow;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedCheckRow {
    pub id: i64,
    pub run_id: String,
    pub state: String,
    pub state_after: Option<String>,
    pub command: String,
    pub started_at: DateTime<Utc>,
    pub began_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub exit_code: Option<i32>,
    pub output: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StopRow {
    pub id: Option<i64>,
    pub item_of_the_rule: Option<String>,
    pub stopped_at: DateTime<Utc>,
    pub session_id: i64,
    pub run_id: String,
    pub variant: String,
    pub state: Value,
    pub answers: Option<Value>,
    pub pushed_back: bool,
    pub asked: Option<Vec<Uuid>>,
    pub open_question: Option<Uuid>,
    pub answered_at: Option<DateTime<Utc>>,
    pub reply_id: Option<Uuid>,
    pub replied_at: Option<DateTime<Utc>>,
    pub open_mail: i64,
    pub act_id: Option<i64>,
    pub acted_at: Option<DateTime<Utc>>,
    pub heard_at: Option<DateTime<Utc>>,
    pub own_work_id: Option<i64>,
    pub own_work_kind: Option<String>,
    pub own_work_ended_at: Option<DateTime<Utc>>,
    pub own_work_open: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MailDependency {
    pub sender_waits: bool,
    pub sent_before: i64,
    pub unread: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnsweredMailRow {
    pub message_id: i64,
    pub message_uuid: Uuid,
    pub body: String,
    pub queued_at: DateTime<Utc>,
    pub to_session_id: i64,
    pub run_id: String,
    pub sender_seat: String,
    pub reply_id: Uuid,
    pub replied_at: DateTime<Utc>,
    pub sender_stopped_at: Option<DateTime<Utc>>,
    pub sender_resumed_at: Option<DateTime<Utc>>,
    pub was_blocked: bool,
    pub state: Option<Value>,
    pub variant: Option<String>,
    pub answer: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OperatorNoteRow {
    pub note_uuid: Uuid,
    pub session_id: i64,
    pub run_id: String,
    pub seat: String,
    pub title: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub is_settled: bool,
    pub updated_at: DateTime<Utc>,
    pub told_id: Option<Uuid>,
    pub told_at: Option<DateTime<Utc>>,
    pub told_body: Option<String>,
    pub linked_id: Option<Uuid>,
    pub linked_at: Option<DateTime<Utc>>,
    pub delivered_id: Option<i64>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub turn_id: Option<i64>,
    pub spoke_at: Option<DateTime<Utc>>,
    pub state: Option<Value>,
    pub variant: Option<String>,
    pub answer: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepRow {
    pub request_id: i64,
    pub run_id: String,
    pub seat: String,
    pub session_id: i64,
    pub trigger: String,
    pub prompt: String,
    pub created_at: DateTime<Utc>,
    pub tools: String,
    pub seconds: Option<i64>,
    pub own_check_running: bool,
    pub commit_event: Option<i64>,
    pub committed_at: Option<DateTime<Utc>>,
    pub awaited_check: Option<i64>,
    pub check_ended_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GateRun {
    pub sha: String,
    pub passed: bool,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GateRow {
    pub failed_sha: String,
    pub decided_at: DateTime<Utc>,
    pub state: Value,
    pub variant: String,
    pub questions: Value,
    pub answers: Option<Value>,
    pub run_id: String,
    pub runs: sqlx::types::Json<Vec<GateRun>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatOfRun {
    pub run_id: String,
    pub session_id: i64,
    pub started_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RemedyRow {
    pub event_id: i64,
    pub run_id: String,
    pub decided_at: DateTime<Utc>,
    pub problem_id: String,
    pub decision: String,
    pub again_id: Option<i64>,
    pub again_at: Option<DateTime<Utc>>,
    pub was_done: bool,
    pub state: Option<Value>,
    pub answer: Option<String>,
}

impl From<FinishedCheckRow> for TreeCheckRow {
    fn from(row: FinishedCheckRow) -> Self {
        Self {
            id: row.id,
            run_id: row.run_id,
            state: row.state,
            state_after: row.state_after,
            command: row.command,
            started_at: row.started_at,
            finished_at: row.finished_at,
            exit_code: row.exit_code,
            output: row.output,
            askers: Vec::new(),
            told: Vec::new(),
        }
    }
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn finished_checks_since(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<FinishedCheckRow>, PersistError> {
        crate::metrics::time_db("learned_finished_checks", async move {
            Ok(sqlx::query_file_as!(
                FinishedCheckRow,
                "src/store/persistence/fleet/learned_sql/finished_checks_since.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn edits_between(
        self,
        runs: &[String],
        from: &[DateTime<Utc>],
        to: &[DateTime<Utc>],
    ) -> Result<Vec<(i64, String)>, PersistError> {
        crate::metrics::time_db("learned_edits_between", async move {
            let rows = sqlx::query_file!(
                "src/store/persistence/fleet/learned_sql/edits_between.sql",
                runs,
                from,
                to,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().map(|r| (r.place, r.path)).collect())
        })
        .await
    }

    pub async fn commands_between(
        self,
        runs: &[String],
        from: &[DateTime<Utc>],
        to: &[DateTime<Utc>],
    ) -> Result<Vec<(i64, String)>, PersistError> {
        crate::metrics::time_db("learned_commands_between", async move {
            let rows = sqlx::query_file!(
                "src/store/persistence/fleet/learned_sql/commands_between.sql",
                runs,
                from,
                to,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().map(|r| (r.place, r.command)).collect())
        })
        .await
    }

    pub async fn triage_answers(
        self,
        receipts: &[i64],
        variant: &str,
    ) -> Result<Vec<(i64, String)>, PersistError> {
        crate::metrics::time_db("learned_triage_answers", async move {
            let rows = sqlx::query_file!(
                "src/store/persistence/fleet/learned_sql/triage_answers.sql",
                receipts,
                variant,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().map(|r| (r.receipt, r.answer)).collect())
        })
        .await
    }

    pub async fn pushes_since(
        self,
        session: Uuid,
        since: Option<DateTime<Utc>>,
    ) -> Result<i64, PersistError> {
        crate::metrics::time_db("learned_pushes_since", async move {
            Ok(sqlx::query_file_scalar!(
                "src/store/persistence/fleet/learned_sql/pushes_since.sql",
                session,
                since,
            )
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn seats_of_runs(self, runs: &[String]) -> Result<Vec<SeatOfRun>, PersistError> {
        crate::metrics::time_db("learned_seats_of_runs", async move {
            Ok(sqlx::query_file_as!(
                SeatOfRun,
                "src/store/persistence/fleet/learned_sql/seats_of_runs.sql",
                runs,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn stops_since(self, since: DateTime<Utc>) -> Result<Vec<StopRow>, PersistError> {
        crate::metrics::time_db("learned_stops_since", async move {
            Ok(sqlx::query_file_as!(
                StopRow,
                "src/store/persistence/fleet/learned_sql/stops_since.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn mail_dependency(
        self,
        (to, from): (Uuid, Uuid),
        (run, task): (&str, &str),
        (body, message): (&str, Option<Uuid>),
    ) -> Result<MailDependency, PersistError> {
        crate::metrics::time_db("learned_mail_dependency", async move {
            Ok(sqlx::query_file_as!(
                MailDependency,
                "src/store/persistence/fleet/learned_sql/mail_dependency.sql",
                to,
                from,
                run,
                task,
                body,
                message,
            )
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn answered_mail_since(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<AnsweredMailRow>, PersistError> {
        crate::metrics::time_db("learned_answered_mail", async move {
            Ok(sqlx::query_file_as!(
                AnsweredMailRow,
                "src/store/persistence/fleet/learned_sql/answered_mail_since.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn operator_notes_since(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<OperatorNoteRow>, PersistError> {
        crate::metrics::time_db("learned_operator_notes", async move {
            Ok(sqlx::query_file_as!(
                OperatorNoteRow,
                "src/store/persistence/fleet/learned_sql/operator_notes_since.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn steps_since(self, since: DateTime<Utc>) -> Result<Vec<StepRow>, PersistError> {
        crate::metrics::time_db("learned_steps_since", async move {
            Ok(sqlx::query_file_as!(
                StepRow,
                "src/store/persistence/fleet/learned_sql/steps_since.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn gates_asked_since(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<GateRow>, PersistError> {
        crate::metrics::time_db("learned_gates_asked", async move {
            Ok(sqlx::query_file_as!(
                GateRow,
                "src/store/persistence/fleet/learned_sql/gates_asked_since.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn remedies_since(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<RemedyRow>, PersistError> {
        crate::metrics::time_db("learned_remedies", async move {
            Ok(sqlx::query_file_as!(
                RemedyRow,
                "src/store/persistence/fleet/learned_sql/remedies_since.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}
