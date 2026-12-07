use super::super::{PersistError, PersistHandle};
use crate::state_store::{RowKey, RowValue};

impl PersistHandle {
    pub async fn load_worker_memos(
        &self,
    ) -> Result<Vec<((String, String), serde_json::Value)>, PersistError> {
        crate::metrics::time_db("load_worker_memos", async move {
            let rows: Vec<(String, String, serde_json::Value)> =
                sqlx::query_as("SELECT worker, key, value FROM state.worker_memos")
                    .fetch_all(&self.pool)
                    .await?;
            Ok(rows
                .into_iter()
                .map(|(worker, key, value)| ((worker, key), value))
                .collect())
        })
        .await
    }

    pub async fn load_worker_memo(
        &self,
        worker: &str,
        key: &str,
    ) -> Result<Option<serde_json::Value>, PersistError> {
        crate::metrics::time_db("load_worker_memo", async move {
            Ok(sqlx::query_scalar(
                "SELECT value FROM state.worker_memos WHERE worker = $1 AND key = $2",
            )
            .bind(worker)
            .bind(key)
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }

    pub(super) async fn write_worker_memos(
        &self,
        rows: &[(RowKey, RowValue)],
    ) -> Result<(), PersistError> {
        let (mut workers, mut keys, mut values) = (Vec::new(), Vec::new(), Vec::new());
        let (mut gone_workers, mut gone_keys) = (Vec::new(), Vec::new());
        for (row, value) in rows {
            let RowKey::WorkerMemo { worker, key } = row else {
                continue;
            };
            match value {
                RowValue::Json { value, .. } => {
                    workers.push(worker.as_str());
                    keys.push(key.as_str());
                    values.push(value.clone());
                }
                _ => {
                    gone_workers.push(worker.as_str());
                    gone_keys.push(key.as_str());
                }
            }
        }
        crate::metrics::time_db("write_worker_memos", async move {
            if !workers.is_empty() {
                sqlx::query(
                    r"INSERT INTO state.worker_memos (worker, key, value, updated_at)
                      SELECT w, k, v, now() FROM unnest($1::text[], $2::text[], $3::jsonb[]) AS u(w, k, v)
                      ON CONFLICT (worker, key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()",
                )
                .bind(&workers)
                .bind(&keys)
                .bind(&values)
                .execute(&self.pool)
                .await?;
            }
            if !gone_workers.is_empty() {
                sqlx::query(
                    r"DELETE FROM state.worker_memos m USING unnest($1::text[], $2::text[]) AS d(w, k)
                       WHERE m.worker = d.w AND m.key = d.k",
                )
                .bind(&gone_workers)
                .bind(&gone_keys)
                .execute(&self.pool)
                .await?;
            }
            Ok(())
        })
        .await
    }
}
