use super::super::PersistError;
use super::EvaluationLabel;

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn apply_evaluation_labels(
        self,
        labels: &[EvaluationLabel],
    ) -> Result<u64, PersistError> {
        if labels.is_empty() {
            return Ok(0);
        }
        let payload = serde_json::to_value(labels)?;
        crate::metrics::time_db("apply_evaluation_labels", async move {
            let mut tx = self.pool.begin().await?;
            let job = crate::scoped_work::execution::current();
            if let Some(j) = &job {
                j.lock(&mut tx).await?;
            }
            let result = sqlx::query!(
                "UPDATE steering.evaluations e
                    SET outcome_label = x.label,
                        label_source = x.source,
                        labelled_at = NOW(),
                        label_evidence = x.evidence
                   FROM jsonb_to_recordset($1::jsonb) AS x(uuid uuid, label text, source text,
                                                           evidence jsonb)
                  WHERE e.uuid = x.uuid
                    AND e.status <> 'dispatched'
                    AND (e.outcome_label IS NULL
                         OR (x.source = 'operator' AND e.label_source IS DISTINCT FROM 'operator')
                         OR (x.source = 'session_reply' AND e.label_source = 'session_reply'
                             AND e.label_evidence->>'labeller_version'
                                 IS DISTINCT FROM x.evidence->>'labeller_version'))",
                payload,
            )
            .execute(&mut *tx)
            .await?;
            let accepted = job.filter(|_| crate::scoped_work::execution::blocked().is_none());
            let done = accepted.as_ref().map(|job| {
                crate::store::persistence::scoped_work::inputs::Completion::Accepted(
                    "labels",
                    job.source_id,
                )
            });
            if let (Some(job), Some(done)) = (accepted, done) {
                job.complete_on(&mut tx, done).await?;
            }
            tx.commit().await?;
            if let Some(done) = done {
                crate::scoped_work::execution::postpone(done);
            }
            Ok(result.rows_affected())
        })
        .await
    }
}
