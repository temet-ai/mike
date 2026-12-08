use uuid::Uuid;

use super::super::{PersistError, PersistHandle};

const EXPECTED_WORKER_CHECK: &str = "SELECT 'missing' AS problem, e.worker
   FROM state.mike_now b
  CROSS JOIN unnest(b.expected_workers) e(worker)
  WHERE b.machine_uuid = $1
    AND NOT EXISTS (SELECT 1 FROM state.workers w
                     WHERE w.machine_uuid = b.machine_uuid AND w.worker = e.worker
                       AND w.boot_id = b.boot_id
                       AND (w.last_outcome = 'declined'
                            OR w.updated_at > now() - make_interval(secs => 2 * w.record_interval_secs)))
 UNION ALL
 SELECT 'unexpected', w.worker
   FROM state.workers w
   JOIN state.mike_now b USING (machine_uuid)
  WHERE b.machine_uuid = $1 AND w.boot_id = b.boot_id
    AND w.worker <> ALL (b.expected_workers)
  ORDER BY 1, 2";

impl PersistHandle {
    pub async fn expected_worker_problems(
        &self,
        machine: Uuid,
    ) -> Result<Vec<(String, String)>, PersistError> {
        crate::metrics::time_db("expected_worker_problems", async move {
            let rows: Vec<(String, String)> = sqlx::query_as(EXPECTED_WORKER_CHECK)
                .bind(machine)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows)
        })
        .await
    }
}
