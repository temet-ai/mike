use chrono::{DateTime, Utc};
use serde::Serialize;

use super::super::PersistError;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThresholdPassRun {
    pub rollup_id: i64,
    pub first_ran_at: DateTime<Utc>,
    pub last_ran_at: DateTime<Utc>,
    pub attempts: i32,
    pub outcome: String,
    pub threshold_mode: String,
    pub rows_written: i32,
    pub applied: i32,
    pub n_by_source: serde_json::Value,
    pub detail: serde_json::Value,
}

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn recent_threshold_pass_runs(
        self,
        limit: i64,
    ) -> Result<Vec<ThresholdPassRun>, PersistError> {
        crate::metrics::time_db("recent_threshold_pass_runs", async move {
            Ok(sqlx::query_as!(
                ThresholdPassRun,
                "SELECT rollup_id, first_ran_at, last_ran_at, attempts, outcome, threshold_mode,
                        rows_written, applied, n_by_source, detail
                   FROM steering.threshold_pass_runs
                  ORDER BY rollup_id DESC
                  LIMIT $1",
                limit
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}
