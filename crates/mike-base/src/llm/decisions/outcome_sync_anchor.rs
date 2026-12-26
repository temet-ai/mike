use crate::store::persistence::PersistError;

impl super::DecisionStore<'_> {
    pub(super) async fn sync_anchored_outcomes(&self) -> Result<u64, PersistError> {
        self.sync_prod_detect_anchor().await
    }

    async fn sync_prod_detect_anchor(&self) -> Result<u64, PersistError> {
        crate::metrics::time_db("sync_prod_detect_anchor", async move {
            Ok(
                sqlx::query_file!("src/llm/decisions/sql/outcomes/prod_detect_message_anchor.sql")
                    .execute(self.0.pool())
                    .await?
                    .rows_affected(),
            )
        })
        .await
    }
}
