use super::super::llm_calls::LlmCallInsert;
use super::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn insert_admitted_llm_call(
        &self,
        admission_id: i64,
        call: LlmCallInsert<'_>,
    ) -> Result<i64, PersistError> {
        let mut tx = self.pool().begin().await?;
        let prior = sqlx::query!(
            "SELECT call_id FROM llm.call_admissions WHERE id = $1 FOR UPDATE",
            admission_id,
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| {
            PersistError::DataInvariant(format!("missing call admission {admission_id}"))
        })?;
        if let Some(id) = prior.call_id {
            return Ok(id);
        }
        let outcome = call.outcome.to_owned();
        let id = self.insert_llm_call_on(&mut *tx, call).await?;
        sqlx::query!(
            "UPDATE llm.call_admissions SET call_id = $2, completed_at = now(), outcome = $3 WHERE id = $1",
            admission_id, id, outcome,
        ).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn settle_unrecorded_llm_admission(
        &self,
        admission_id: i64,
        outcome: &str,
    ) -> Result<(), PersistError> {
        sqlx::query!(
            "UPDATE llm.call_admissions SET completed_at = now(), outcome = $2 WHERE id = $1 AND completed_at IS NULL",
            admission_id, outcome,
        ).execute(self.pool()).await?;
        Ok(())
    }
}
