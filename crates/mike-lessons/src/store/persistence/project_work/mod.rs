use chrono::{DateTime, Duration, Utc};
use sqlx::types::Json;
use uuid::Uuid;

use super::lessons_repo::LessonsDb;
use super::{PersistError, PersistHandle};
use crate::scoped_work::Executor;
use crate::store::models::RowChangedTable;

mod progress;
#[cfg(test)]
mod progress_tests;

pub use progress::{Progress, Refusal, Unanswered};

type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

const LESSONS: &[RowChangedTable] = &[RowChangedTable::Lessons];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    RawToDaily,
    DailyToLongTerm,
}

impl Purpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RawToDaily => "raw_to_daily",
            Self::DailyToLongTerm => "daily_to_long_term",
        }
    }

    fn idle_mark(self) -> &'static str {
        match self {
            Self::RawToDaily => "lessons.no_project_to_consolidate",
            Self::DailyToLongTerm => "lessons.no_project_for_the_night",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    AfterIdle(Duration),
    Nightly {
        cutoff: DateTime<Utc>,
        next: DateTime<Utc>,
    },
}

impl Ready {
    pub fn purpose(self) -> Purpose {
        match self {
            Self::AfterIdle(_) => Purpose::RawToDaily,
            Self::Nightly { .. } => Purpose::DailyToLongTerm,
        }
    }

    pub fn cutoff(self) -> DateTime<Utc> {
        match self {
            Self::AfterIdle(idle) => Utc::now() - idle,
            Self::Nightly { cutoff, .. } => cutoff,
        }
    }

    fn next(self) -> Option<DateTime<Utc>> {
        match self {
            Self::AfterIdle(_) => None,
            Self::Nightly { next, .. } => Some(next),
        }
    }

    fn idle_secs(self) -> i64 {
        match self {
            Self::AfterIdle(idle) => idle.num_seconds(),
            Self::Nightly { .. } => 0,
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Claim {
    pub id: i64,
    pub project_id: i64,
    pub machine_uuid: Uuid,
    pub boot_id: i64,
    pub fence: i64,
    pub attempts: i32,
    pub waits: i32,
    pub refused: Json<Vec<Refusal>>,
    pub unanswered: Json<Vec<Unanswered>>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct WaitingLesson {
    pub id: i64,
    pub revision: i32,
    pub text: String,
    pub agent_id: Option<i64>,
}

impl Claim {
    pub async fn lock(&self, tx: &mut Tx<'_>) -> Result<bool, PersistError> {
        let project = sqlx::query(
            "SELECT 1 FROM projects.projects
              WHERE id = $1 AND merged_into_id IS NULL FOR KEY SHARE",
        )
        .bind(self.project_id)
        .fetch_optional(&mut **tx)
        .await?;
        if project.is_none() {
            return Ok(false);
        }
        let work = sqlx::query(include_str!("lock_work.sql"))
            .bind(self.id)
            .bind(self.fence)
            .bind(self.machine_uuid)
            .bind(self.boot_id)
            .fetch_optional(&mut **tx)
            .await?;
        Ok(work.is_some())
    }

    pub async fn settle(
        &self,
        tx: &mut Tx<'_>,
        progress: Progress,
        result: &str,
    ) -> Result<(), PersistError> {
        let release = Release {
            delay: Duration::zero(),
            attempts: 0,
            waits: 0,
            progress,
            error: None,
            result: Some(result),
        };
        self.release(tx, release).await
    }

    pub async fn wait(
        &self,
        tx: &mut Tx<'_>,
        progress: Progress,
        error: &str,
    ) -> Result<(), PersistError> {
        let waits = if progress.answered { 0 } else { self.waits };
        let release = Release {
            delay: progress::wait_delay(waits),
            attempts: self.attempts,
            waits: waits.saturating_add(1),
            progress,
            error: Some(error),
            result: None,
        };
        self.release(tx, release).await
    }

    pub async fn hand_back(
        &self,
        tx: &mut Tx<'_>,
        progress: Progress,
        error: &str,
    ) -> Result<(), PersistError> {
        let release = Release {
            delay: Duration::zero(),
            attempts: self.attempts,
            waits: if progress.answered { 0 } else { self.waits },
            progress,
            error: Some(error),
            result: None,
        };
        self.release(tx, release).await
    }

    pub async fn fail(&self, db: &PersistHandle, error: &str) -> Result<(), PersistError> {
        let mut tx = db.pool().begin().await?;
        if !self.lock(&mut tx).await? {
            return Ok(());
        }
        let release = Release {
            delay: progress::retry_delay(self.attempts),
            attempts: self.attempts.saturating_add(1),
            waits: self.waits,
            progress: Progress::of(self),
            error: Some(error),
            result: None,
        };
        self.release(&mut tx, release).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn release(&self, tx: &mut Tx<'_>, release: Release<'_>) -> Result<(), PersistError> {
        sqlx::query(include_str!("release.sql"))
            .bind(self.id)
            .bind(self.fence)
            .bind(release.delay.as_seconds_f64())
            .bind(release.attempts)
            .bind(release.waits)
            .bind(Json(release.progress.refused))
            .bind(Json(release.progress.unanswered))
            .bind(release.error.map(progress::shortened))
            .bind(release.result)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }
}

struct Release<'a> {
    delay: Duration,
    attempts: i32,
    waits: i32,
    progress: Progress,
    error: Option<&'a str>,
    result: Option<&'a str>,
}

pub async fn close(
    conn: &mut sqlx::PgConnection,
    project: i64,
    reason: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE state.project_work
            SET closed_at = now(), closed_reason = $2, fence = fence + 1, machine_uuid = NULL,
                boot_id = NULL, expires_at = NULL, updated_at = now()
          WHERE project_id = $1 AND closed_at IS NULL",
    )
    .bind(project)
    .bind(reason)
    .execute(conn)
    .await?;
    Ok(())
}

impl LessonsDb<'_> {
    pub fn forget_idle_projects(self) {
        for purpose in [Purpose::RawToDaily, Purpose::DailyToLongTerm] {
            self.forget_fresh(purpose.idle_mark());
        }
    }

    pub async fn claim_due_projects(
        self,
        executor: Executor,
        ready: Ready,
        limit: i64,
    ) -> Result<Vec<Claim>, PersistError> {
        let mark = ready.purpose().idle_mark();
        if self.is_fresh(mark, LESSONS, Utc::now()) {
            return Ok(Vec::new());
        }
        let ticket = self.fresh_ticket();
        let claims = self.claim_projects(executor, ready, limit).await?;
        if claims.is_empty() {
            self.mark_fresh(mark, ticket, self.next_project_due(ready).await?);
        }
        Ok(claims)
    }

    pub async fn claim_projects(
        self,
        executor: Executor,
        ready: Ready,
        limit: i64,
    ) -> Result<Vec<Claim>, PersistError> {
        crate::metrics::time_db("claim_project_work", async move {
            Ok(sqlx::query_as(include_str!("claim.sql"))
                .bind(ready.purpose().as_str())
                .bind(ready.cutoff())
                .bind(executor.machine)
                .bind(executor.boot_id)
                .bind(limit)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }

    pub async fn next_project_due(
        self,
        ready: Ready,
    ) -> Result<Option<DateTime<Utc>>, PersistError> {
        crate::metrics::time_db("next_project_work_due", async move {
            Ok(sqlx::query_scalar(include_str!("next_due.sql"))
                .bind(ready.purpose().as_str())
                .bind(ready.cutoff())
                .bind(ready.next())
                .bind(ready.idle_secs() as f64)
                .fetch_one(&self.pool)
                .await?)
        })
        .await
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub async fn waiting_projects(
        self,
        purpose: Purpose,
        cutoff: DateTime<Utc>,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("projects_with_waiting_lessons", async move {
            Ok(sqlx::query_scalar(
                "SELECT DISTINCT project_id FROM state.project_lessons_waiting
                  WHERE purpose = $1 AND since < $2 ORDER BY project_id",
            )
            .bind(purpose.as_str())
            .bind(cutoff)
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn eligible_raw_lessons(
        self,
        project: i64,
        limit: i64,
    ) -> Result<Vec<WaitingLesson>, PersistError> {
        crate::metrics::time_db("eligible_raw_lessons", async move {
            Ok(sqlx::query_as(include_str!("eligible_raw_lessons.sql"))
                .bind(project)
                .bind(limit)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }
}
