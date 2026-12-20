use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::{PersistError, PersistHandle, lock_claim};
use crate::scoped_work::WorkClaim;

#[derive(Debug, Clone)]
pub struct Input {
    pub claim: WorkClaim,
    pub item: i64,
    pub revision: i64,
    pub event: String,
    pub source_id: i64,
    pub request_id: Option<i64>,
    pub failures: i32,
    pub session_uuid: Uuid,
    pub answers: Option<Value>,
    pub paid_call: Option<NaiveDate>,
}

#[derive(Debug, Default)]
pub struct Progress {
    pub answers: Option<Value>,
    pub refused_by: Option<String>,
}

impl Progress {
    pub fn is_empty(&self) -> bool {
        self.answers.is_none() && self.refused_by.is_none()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Completion {
    Accepted(&'static str, i64),
    Empty,
    Skip,
    Ended(&'static str),
    Wait(&'static str, i32),
    Failure(&'static str),
}

impl Input {
    pub async fn lock(&self, tx: &mut Transaction<'_, Postgres>) -> Result<(), PersistError> {
        if lock_claim(tx, &self.claim).await?
            && sqlx::query_scalar!(
                "SELECT id FROM state.session_inputs
             WHERE work_id=$1 AND id=$2 AND generation=$3 AND completed_at IS NULL FOR UPDATE",
                self.claim.id,
                self.item,
                self.revision
            )
            .fetch_optional(&mut **tx)
            .await?
            .is_some()
        {
            sqlx::query_scalar!(
                "SELECT set_config('mike.session_writer',$1,true)",
                format!("{}:{}", self.claim.id, self.claim.fence)
            )
            .fetch_one(&mut **tx)
            .await?;
            return Ok(());
        }
        Err(PersistError::DataInvariant(
            "session input expired or superseded".into(),
        ))
    }

    pub async fn enqueue(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        actor: &str,
        step: &Step<'_>,
    ) -> Result<(), PersistError> {
        sqlx::query!(
            "SELECT state.queue_session_input($1,$2,$3,$4,$5,$6,$7,$8,$9)",
            self.claim.session_id(),
            actor,
            step.event,
            step.source_id,
            self.claim.input_turn_id,
            self.request_id,
            step.deadline,
            step.instance,
            step.precedence
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub async fn complete_on(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        completion: Completion,
    ) -> Result<(), PersistError> {
        if !self.finish_on(tx, completion).await? {
            return Err(PersistError::DataInvariant(
                "session result lost ownership".into(),
            ));
        }
        Ok(())
    }

    async fn finish_on(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        completion: Completion,
    ) -> Result<bool, PersistError> {
        let (reason, result, delay) = match completion {
            Completion::Accepted(name, id) => (name, Some(id), None),
            Completion::Empty => ("empty", None, None),
            Completion::Skip => ("policy_skip", None, None),
            Completion::Ended(reason) => (reason, None, None),
            Completion::Wait(reason, secs) => (reason, None, Some(secs.max(1))),
            Completion::Failure(reason) => {
                (reason, None, Some(30_i32 << self.failures.clamp(0, 7)))
            }
        };
        Ok(sqlx::query_scalar!(
            r#"SELECT state.finish_session_input($1,$2,$3,$4,$5,$6,$7,$8) AS "done!""#,
            self.claim.id,
            self.claim.fence,
            self.item,
            self.revision,
            reason,
            result,
            delay,
            matches!(completion, Completion::Failure(_))
        )
        .fetch_one(&mut **tx)
        .await?)
    }

    pub async fn save_progress(
        &self,
        db: &PersistHandle,
        progress: &Progress,
    ) -> Result<(), PersistError> {
        sqlx::query!(
            "UPDATE state.session_inputs i
                SET answers=coalesce($5,i.answers), refused_by=coalesce($6,i.refused_by),
                    refusals=i.refusals+($6::text IS NOT NULL)::int
               FROM state.session_work w
              WHERE i.id=$1 AND i.generation=$2 AND i.completed_at IS NULL
                AND w.id=i.work_id AND w.id=$3 AND w.fence=$4 AND w.status='running'",
            self.item,
            self.revision,
            self.claim.id,
            self.claim.fence,
            progress.answers,
            progress.refused_by
        )
        .execute(&db.pool)
        .await?;
        Ok(())
    }

    pub async fn finish(
        &self,
        db: &PersistHandle,
        completion: Completion,
    ) -> Result<bool, PersistError> {
        let mut tx = db.pool.begin().await?;
        if !lock_claim(&mut tx, &self.claim).await? {
            return Ok(false);
        }
        let accepted = self.finish_on(&mut tx, completion).await?;
        tx.commit().await?;
        Ok(accepted)
    }
}

pub struct Step<'a> {
    pub instance: &'a str,
    pub event: &'a str,
    pub source_id: i64,
    pub deadline: DateTime<Utc>,
    pub precedence: i64,
}
