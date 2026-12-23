use super::super::PersistError;

impl crate::store::persistence::eval_repo::EvalDb<'_> {
    pub async fn clear_settled_demotions(self) -> Result<Vec<String>, PersistError> {
        crate::metrics::time_db("eval_clear_settled_demotions", async move {
            Ok(sqlx::query_file_scalar!(
                "src/store/persistence/eval_metrics/clear_settled_demotions.sql"
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}
