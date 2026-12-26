use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn record_client_stages(
        &self,
        session_uuid: Uuid,
        stages: &[&str],
    ) -> Result<(), PersistError> {
        let stages: Vec<String> = stages.iter().map(|s| (*s).to_owned()).collect();
        crate::metrics::time_db("record_client_stages", async move {
            sqlx::query(
                r"INSERT INTO sessions.client_stages AS cs (session_uuid, stages)
                  VALUES ($1, $2)
                  ON CONFLICT (session_uuid) DO UPDATE
                     SET stages = ARRAY(
                             SELECT DISTINCT unnest(cs.stages || excluded.stages) ORDER BY 1
                         ),
                         updated_at = now()",
            )
            .bind(session_uuid)
            .bind(&stages)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn forget_client_stages(&self, session_uuid: Uuid) -> Result<(), PersistError> {
        crate::metrics::time_db("forget_client_stages", async move {
            sqlx::query("DELETE FROM sessions.client_stages WHERE session_uuid = $1")
                .bind(session_uuid)
                .execute(&self.pool)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn recent_client_stages(
        &self,
        since: DateTime<Utc>,
    ) -> Result<Vec<(Uuid, Vec<String>)>, PersistError> {
        crate::metrics::time_db("recent_client_stages", async move {
            let rows: Vec<(Uuid, Vec<String>)> = sqlx::query_as(
                r"SELECT session_uuid, stages
                    FROM sessions.client_stages
                   WHERE updated_at >= $1",
            )
            .bind(since)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }
}

#[cfg(test)]
#[path = "client_stages_db_tests.rs"]
mod client_stages_db_tests;
