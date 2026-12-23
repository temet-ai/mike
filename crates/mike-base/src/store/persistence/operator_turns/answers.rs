use std::collections::HashMap;

use crate::store::persistence::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn turn_answers(
        &self,
        turn_ids: &[i64],
    ) -> Result<HashMap<i64, String>, PersistError> {
        if turn_ids.is_empty() {
            return Ok(HashMap::new());
        }
        crate::metrics::time_db("turn_answers", async move {
            let rows = sqlx::query!(
                r#"SELECT a.turn_id AS "turn_id!", a.answer AS "answer!"
                     FROM memory.turn_answers($1) a
                    WHERE a.answer IS NOT NULL"#,
                turn_ids,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().map(|r| (r.turn_id, r.answer)).collect())
        })
        .await
    }
}
