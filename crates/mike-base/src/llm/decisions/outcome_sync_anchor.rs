use crate::store::persistence::PersistError;

impl super::DecisionStore<'_> {
    pub(super) async fn sync_anchored_outcomes(&self) -> Result<u64, PersistError> {
        let prod = self.sync_prod_detect_anchor().await?;
        let judges = self.sync_turn_judge_gold_axes().await?;
        Ok(prod + judges)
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

    async fn sync_turn_judge_gold_axes(&self) -> Result<u64, PersistError> {
        crate::metrics::time_db("sync_turn_judge_gold_axes", async move {
            Ok(
                sqlx::query_file!("src/llm/decisions/sql/outcomes/turn_judge_gold_axes.sql")
                    .execute(self.0.pool())
                    .await?
                    .rows_affected(),
            )
        })
        .await
    }
}
