use chrono::{DateTime, Utc};

use super::PersistError;
use crate::analysis::phrase_point::refined::DecidedFinding;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct FindingInForce {
    pub category: String,
    pub match_start: i32,
    pub kept: bool,
}

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn store_phrase_decisions(
        self,
        request_id: i64,
        record_id: Option<i64>,
        rows: &[DecidedFinding],
    ) -> Result<Vec<FindingInForce>, PersistError> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let payload = serde_json::to_value(rows)?;
        crate::metrics::time_db("store_phrase_decisions", async move {
            let mut tx = self.pool.begin().await?;
            sqlx::query(include_str!("store.sql"))
                .bind(request_id)
                .bind(record_id)
                .bind(payload)
                .execute(&mut *tx)
                .await?;
            sqlx::query(include_str!("withdraw.sql"))
                .bind(request_id)
                .execute(&mut *tx)
                .await?;
            let in_force = sqlx::query_as(
                "SELECT category, match_start, kept
                   FROM requests.findings_decided WHERE request_id = $1",
            )
            .bind(request_id)
            .fetch_all(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(in_force)
        })
        .await
    }

    pub async fn drop_excused_findings_since(
        self,
        since: DateTime<Utc>,
    ) -> Result<i64, PersistError> {
        crate::metrics::time_db("drop_excused_findings_since", async move {
            Ok(sqlx::query_scalar(include_str!("reconcile.sql"))
                .bind(since)
                .fetch_one(&self.pool)
                .await?)
        })
        .await
    }

    pub async fn mark_findings_delivered(
        self,
        source_request_id: i64,
        delivered_request_id: Option<i64>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("mark_findings_delivered", async move {
            Ok(sqlx::query(
                "UPDATE requests.diagnostic_decisions
                    SET delivered_at = now(), delivered_request_id = $2
                  WHERE request_id = $1
                    AND kept
                    AND delivered_at IS NULL",
            )
            .bind(source_request_id)
            .bind(delivered_request_id)
            .execute(&self.pool)
            .await?
            .rows_affected())
        })
        .await
    }
}

#[cfg(test)]
mod tests;
