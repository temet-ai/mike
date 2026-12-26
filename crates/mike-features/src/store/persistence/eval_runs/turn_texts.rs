use super::super::PersistError;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PrelabelTurn {
    pub turn_id: i64,
    pub session_id: i64,
    pub user_prompt: String,
    pub closing_reply: Option<String>,
    pub next_prompt: String,
}

impl crate::store::persistence::eval_repo::EvalDb<'_> {
    pub async fn prelabel_turns(
        self,
        ids: &[i64],
        most: usize,
    ) -> Result<Vec<PrelabelTurn>, PersistError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = ids.to_vec();
        let most = i64::try_from(most).unwrap_or(i64::MAX);
        crate::metrics::time_db("prelabel_turns", async move {
            Ok(
                sqlx::query_as::<_, PrelabelTurn>(include_str!("prelabel_turns.sql"))
                    .bind(&ids)
                    .bind(most)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }
}

#[cfg(test)]
#[path = "turn_texts_tests.rs"]
mod tests;
