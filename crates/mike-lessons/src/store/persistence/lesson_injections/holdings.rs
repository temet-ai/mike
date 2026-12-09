use chrono::{DateTime, Utc};

use super::super::PersistError;
use crate::held_blocks::BlockKey;

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn record_lesson_holdings(
        self,
        session_uuid: &str,
        route: &str,
        lessons: &[(i64, i32)],
        carrier: Option<&BlockKey>,
    ) -> Result<u64, PersistError> {
        if lessons.is_empty() {
            return Ok(0);
        }
        let ids: Vec<i64> = lessons.iter().map(|(id, _)| *id).collect();
        let revisions: Vec<i32> = lessons.iter().map(|(_, revision)| *revision).collect();
        let block_source = carrier.map(|key| key.source.clone());
        let block_sha256 = carrier.map(|key| key.sha256.clone());
        crate::metrics::time_db("record_lesson_holdings", async move {
            let result = sqlx::query!(
                "WITH context AS (
                      SELECT c.began_at
                        FROM sessions.sessions s
                        JOIN LATERAL state.current_context(s.id) c ON true
                       WHERE s.session_uuid = $1::text::uuid
                  )
                  INSERT INTO memory.lesson_holdings
                      (session_uuid, lesson_id, revision, route, block_source, block_sha256)
                  SELECT $1::text::uuid, l.id, u.revision, $2, $5, $6
                    FROM UNNEST($3::bigint[], $4::int[]) AS u(lesson_id, revision)
                    JOIN memory.lessons l ON l.id = u.lesson_id
                  ON CONFLICT (session_uuid, lesson_id) DO UPDATE SET
                     revision = EXCLUDED.revision,
                     route = EXCLUDED.route,
                     block_source = EXCLUDED.block_source,
                     block_sha256 = EXCLUDED.block_sha256,
                     held_at = now()
                   WHERE memory.lesson_holdings.revision IS DISTINCT FROM EXCLUDED.revision
                      OR memory.lesson_holdings.block_sha256 IS DISTINCT FROM EXCLUDED.block_sha256
                      OR memory.lesson_holdings.held_at < (SELECT began_at FROM context)",
                session_uuid,
                route,
                &ids,
                &revisions,
                block_source,
                block_sha256,
            )
            .execute(&self.pool)
            .await?;
            Ok(result.rows_affected())
        })
        .await
    }

    pub async fn forget_lesson_holdings(self, session_uuid: &str) -> Result<u64, PersistError> {
        crate::metrics::time_db("forget_lesson_holdings", async move {
            let result = sqlx::query!(
                "DELETE FROM memory.lesson_holdings WHERE session_uuid = $1::text::uuid",
                session_uuid,
            )
            .execute(&self.pool)
            .await?;
            Ok(result.rows_affected())
        })
        .await
    }

    pub async fn recent_client_sessions(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<String>, PersistError> {
        crate::metrics::time_db("recent_client_sessions", async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT session_uuid::text AS "session!"
                     FROM memory.lesson_delivery_arms
                    WHERE COALESCE(last_call_at, last_delivery_at,
                                   CASE WHEN declared_at IS NULL THEN decided_at END) >= $1"#,
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}
