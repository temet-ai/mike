pub mod allowance;
pub mod checkpoints;
pub mod inputs;
use sqlx::{Postgres, Transaction};

use super::{PersistError, PersistHandle};
use crate::scoped_work::WorkClaim;

pub async fn lock_claim(
    tx: &mut Transaction<'_, Postgres>,
    claim: &WorkClaim,
) -> Result<bool, PersistError> {
    Ok(sqlx::query_file!(
        "src/store/persistence/scoped_work/lock.sql",
        claim.id,
        claim.fence,
        claim.executor.machine,
        claim.executor.boot_id,
        claim.generation,
    )
    .fetch_optional(&mut **tx)
    .await?
    .is_some())
}

pub async fn complete_claim(
    tx: &mut Transaction<'_, Postgres>,
    claim: &WorkClaim,
    result: &str,
    cooldown_secs: i32,
) -> Result<(), PersistError> {
    sqlx::query_file!(
        "src/store/persistence/scoped_work/complete.sql",
        claim.id,
        claim.fence,
        claim.generation,
        claim.input_turn_id,
        result,
        cooldown_secs,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl PersistHandle {
    pub async fn settle_session_work(
        &self,
        claim: &WorkClaim,
        result: &str,
    ) -> Result<bool, PersistError> {
        let mut tx = self.pool.begin().await?;
        if !lock_claim(&mut tx, claim).await? {
            tx.rollback().await?;
            return Ok(false);
        }
        complete_claim(&mut tx, claim, result, 0).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn defer_session_work(
        &self,
        claim: &WorkClaim,
        reason: &str,
    ) -> Result<bool, PersistError> {
        let rows = sqlx::query_file!(
            "src/store/persistence/scoped_work/defer.sql",
            claim.id,
            claim.fence,
            claim.executor.machine,
            claim.executor.boot_id,
            reason,
        )
        .execute(&self.pool)
        .await?;
        Ok(rows.rows_affected() == 1)
    }

    pub async fn release_session_work(
        &self,
        claim: &WorkClaim,
        reason: &str,
        wait_secs: i32,
    ) -> Result<bool, PersistError> {
        let rows = sqlx::query_file!(
            "src/store/persistence/scoped_work/release.sql",
            claim.id,
            claim.fence,
            claim.executor.machine,
            claim.executor.boot_id,
            reason,
            wait_secs,
        )
        .execute(&self.pool)
        .await?;
        Ok(rows.rows_affected() == 1)
    }

    pub async fn recover_session_work(&self, actor: &str) -> Result<(), PersistError> {
        sqlx::query_file!("src/store/persistence/scoped_work/recover.sql", actor)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
