use std::collections::HashMap;

use chrono::{DateTime, Utc};

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy)]
pub struct AskedOf<'a> {
    pub point: &'a str,
    pub question_set: &'a str,
    pub answerer: &'a str,
    pub reads_embeddings: bool,
}

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn last_refusals(
        self,
        asked: AskedOf<'_>,
        since: DateTime<Utc>,
        requests: &[i64],
    ) -> Result<HashMap<i64, String>, PersistError> {
        crate::metrics::time_db("last_refusals", async move {
            let refused: Vec<(i64, String)> = sqlx::query_as(
                "WITH refused AS (
                     SELECT DISTINCT ON (r.request_id)
                            r.request_id, r.operator_turn_id, r.error, a.asked_at
                       FROM decisions.records r
                       JOIN decisions.attempts a ON a.record_id = r.id
                      WHERE r.point = $1
                        AND r.question_set = $2
                        AND r.created_at >= $3
                        AND r.request_id = ANY($4)
                        AND r.outcome = 'schema_error'
                        AND r.error IS NOT NULL
                        AND a.answerer_revision = $5
                      ORDER BY r.request_id, r.id DESC)
                 SELECT f.request_id, f.error
                   FROM refused f
                  WHERE NOT $6
                     OR NOT EXISTS (
                            SELECT 1
                              FROM memory.operator_turns t
                              JOIN memory.operator_turn_chunks c ON c.turn_id = t.id
                             WHERE (t.id = f.operator_turn_id
                                    OR t.start_request_id = f.request_id)
                               AND c.embedded_at > f.asked_at)",
            )
            .bind(asked.point)
            .bind(asked.question_set)
            .bind(since)
            .bind(requests)
            .bind(asked.answerer)
            .bind(asked.reads_embeddings)
            .fetch_all(&self.pool)
            .await?;
            Ok(refused.into_iter().collect())
        })
        .await
    }
}
