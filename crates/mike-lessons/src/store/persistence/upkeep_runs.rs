use chrono::{DateTime, Utc};
use sqlx::PgConnection;

use super::PersistError;
use super::lessons_repo::LessonsDb;

const UPKEEP_LOCK: &str = "mike:lesson_upkeep";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct UpkeepRun {
    pub id: i64,
    pub running: bool,
}

impl LessonsDb<'_> {
    pub async fn open_upkeep_run(
        self,
        cutoff: DateTime<Utc>,
        trigger: &str,
    ) -> Result<UpkeepRun, PersistError> {
        crate::metrics::time_db("open_upkeep_run", async move {
            sqlx::query(
                "INSERT INTO memory.consolidation_runs (run_kind_id, trigger_id, status_id, cutoff)
                 SELECT k.id, t.id, s.id, $1
                   FROM memory.consolidation_run_kinds k, memory.consolidation_triggers t,
                        memory.consolidation_run_statuses s
                  WHERE k.code = 'upkeep' AND t.code = $2 AND s.code = 'running'
                 ON CONFLICT (cutoff) DO NOTHING",
            )
            .bind(cutoff)
            .bind(trigger)
            .execute(&self.pool)
            .await?;
            Ok(sqlx::query_as(
                "SELECT r.id, s.code = 'running' AS running
                   FROM memory.consolidation_runs r
                   JOIN memory.consolidation_run_statuses s ON s.id = r.status_id
                  WHERE r.cutoff = $1",
            )
            .bind(cutoff)
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn try_lock_upkeep(self, conn: &mut PgConnection) -> Result<bool, PersistError> {
        Ok(
            sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1, 0))")
                .bind(UPKEEP_LOCK)
                .fetch_one(conn)
                .await?,
        )
    }

    pub async fn take_upkeep_run(
        self,
        conn: &mut PgConnection,
        cutoff: DateTime<Utc>,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("take_upkeep_run", async move {
            sqlx::query(
                "UPDATE memory.consolidation_runs r
                    SET status_id = failed.id, finished_at = now(),
                        error = 'no machine finished it before the next nightly hour'
                   FROM memory.consolidation_run_statuses failed,
                        memory.consolidation_run_statuses running
                  WHERE failed.code = 'failed' AND running.code = 'running'
                    AND r.cutoff < $1 AND r.status_id = running.id",
            )
            .bind(cutoff)
            .execute(&mut *conn)
            .await?;
            let taken = sqlx::query(
                "SELECT 1 FROM memory.consolidation_runs r
                   JOIN memory.consolidation_run_statuses s ON s.id = r.status_id
                  WHERE r.cutoff = $1 AND s.code = 'running' FOR UPDATE OF r",
            )
            .bind(cutoff)
            .fetch_optional(conn)
            .await?;
            Ok(taken.is_some())
        })
        .await
    }
}
