use serde::Serialize;

use super::super::PersistError;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ThresholdPassRunWrite {
    pub rollup_id: i64,
    pub outcome: String,
    pub threshold_mode: String,
    pub rows_written: i32,
    pub applied: i32,
    pub n_by_source: serde_json::Value,
    pub detail: serde_json::Value,
}

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn record_threshold_pass_run(
        self,
        run: &ThresholdPassRunWrite,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("record_threshold_pass_run", async move {
            sqlx::query!(
                "INSERT INTO steering.threshold_pass_runs
                        (rollup_id, outcome, threshold_mode, rows_written, applied, n_by_source, detail)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (rollup_id) DO UPDATE
                    SET last_ran_at = now(),
                        attempts = steering.threshold_pass_runs.attempts + 1,
                        outcome = EXCLUDED.outcome,
                        threshold_mode = EXCLUDED.threshold_mode,
                        rows_written = EXCLUDED.rows_written,
                        applied = EXCLUDED.applied,
                        n_by_source = EXCLUDED.n_by_source,
                        detail = EXCLUDED.detail",
                run.rollup_id,
                run.outcome,
                run.threshold_mode,
                run.rows_written,
                run.applied,
                run.n_by_source,
                run.detail
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
}
