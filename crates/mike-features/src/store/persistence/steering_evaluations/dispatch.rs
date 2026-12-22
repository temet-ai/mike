use super::super::PersistError;
use super::NewEvaluation;

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn insert_evaluation_dispatched(
        self,
        new: &NewEvaluation<'_>,
    ) -> Result<uuid::Uuid, PersistError> {
        crate::metrics::time_db("insert_evaluation_dispatched", async move {
            sqlx::query_scalar!(
                r#"INSERT INTO steering.evaluations
                           (steerer_id, session_id, operator_turn_id, status, mode, bundle_id,
                            trigger_point, trigger_request_id, session_input_id)
                       VALUES ($1, $2, $3, 'dispatched', $4, $5, $6, $7, $8)
                       ON CONFLICT (session_input_id,question) WHERE session_input_id IS NOT NULL
                       DO UPDATE SET dispatched_at=now() WHERE evaluations.status='dispatched'
                       RETURNING uuid AS "uuid!""#,
                new.steerer_id,
                new.session_id,
                new.operator_turn_id,
                new.mode.code(),
                new.bundle_id,
                new.trigger_point,
                new.trigger_request_id,
                crate::scoped_work::execution::current().map(|job| job.item),
            )
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| {
                PersistError::DataInvariant("evaluation insert returned no row".to_owned())
            })
        })
        .await
    }
}
