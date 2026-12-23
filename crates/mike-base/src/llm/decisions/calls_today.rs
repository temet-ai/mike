use crate::store::persistence::PersistError;

impl super::DecisionStore<'_> {
    pub async fn calls_today(&self, point: &str) -> Result<i64, PersistError> {
        crate::metrics::time_db("decision_calls_today", async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT count(*) AS "count!"
                     FROM decisions.records
                    WHERE point = $1
                      AND created_at >= date_trunc('day', now(), 'UTC')
                      AND mode IN ('on', 'shadow')
                      AND outcome <> 'no_key'
                      AND outcome NOT LIKE 'refused%'"#,
                point,
            )
            .fetch_one(self.0.pool())
            .await?)
        })
        .await
    }
}
