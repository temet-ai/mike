use sqlx::{Postgres, Transaction};

use super::super::PersistError;

pub struct GenerationClaim(Transaction<'static, Postgres>);

impl GenerationClaim {
    pub async fn release(self) -> Result<(), PersistError> {
        self.0.rollback().await?;
        Ok(())
    }
}

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn claim_generation_passes(
        self,
        rollup_id: i64,
    ) -> Result<Option<GenerationClaim>, PersistError> {
        crate::metrics::time_db("claim_generation_passes", async move {
            let mut tx = self.pool.begin().await?;
            let locked = sqlx::query_scalar!(
                r#"SELECT pg_try_advisory_xact_lock(
                       hashtextextended('mike:cross_session:generation:' || $1::bigint, 0)
                   ) AS "locked!""#,
                rollup_id,
            )
            .fetch_one(&mut *tx)
            .await?;
            let open = locked
                && sqlx::query_scalar!(
                    r#"SELECT NOT EXISTS (SELECT 1 FROM steering.threshold_pass_runs
                                           WHERE rollup_id = $1 AND outcome <> 'error') AS "open!""#,
                    rollup_id,
                )
                .fetch_one(&mut *tx)
                .await?;
            if !open {
                tx.rollback().await?;
                return Ok(None);
            }
            Ok(Some(GenerationClaim(tx)))
        })
        .await
    }
}
