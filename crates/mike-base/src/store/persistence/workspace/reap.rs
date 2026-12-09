use super::{ReapCandidate, ReapOutcome};
use crate::session_state::EndReason;
use crate::store::persistence::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn fetch_reap_candidates(
        &self,
        current_boot_id: &str,
        lapsed_before: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<ReapCandidate>, PersistError> {
        crate::metrics::time_db("workspace_fetch_reap_candidates", async move {
            let rows = sqlx::query!(
                r#"SELECT session_id,
                          CASE WHEN boot_id = $1 THEN pid END AS pid,
                          lease_expires_at < $2 AS "lapsed!"
                     FROM workspace.session_registrations
                    WHERE released_at IS NULL
                      AND ((pid IS NOT NULL AND boot_id = $1) OR lease_expires_at < $2)"#,
                current_boot_id,
                lapsed_before,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| ReapCandidate {
                    session_id: r.session_id,
                    pid: r.pid,
                    lapsed: r.lapsed,
                })
                .collect())
        })
        .await
    }

    pub async fn reap_dead_registrations(
        &self,
        reaped: &[(i64, EndReason)],
    ) -> Result<ReapOutcome, PersistError> {
        if reaped.is_empty() {
            return Ok(ReapOutcome { reaped: 0 });
        }
        let session_ids: Vec<i64> = reaped.iter().map(|(id, _)| *id).collect();
        let reasons: Vec<String> = reaped
            .iter()
            .map(|(_, reason)| reason.as_str().to_owned())
            .collect();
        crate::metrics::time_db("workspace_reap_dead_registrations", async move {
            let mut tx = self.pool.begin().await?;
            PersistHandle::lock_sessions(&mut tx, &session_ids).await?;
            let row = sqlx::query_file!(
                "src/store/persistence/workspace/reap_end.sql",
                &session_ids,
                &reasons,
            )
            .fetch_one(&mut *tx)
            .await?;
            tx.commit().await?;
            if row.count > 0 {
                self.note_registration_released();
                self.registrations_changed(None);
            }
            Ok(ReapOutcome { reaped: row.count })
        })
        .await
    }
}
