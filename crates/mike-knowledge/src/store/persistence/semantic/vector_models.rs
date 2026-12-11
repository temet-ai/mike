use chrono::{DateTime, Utc};
use serde::Serialize;

use super::super::PersistError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VectorModelRow {
    pub table_name: String,
    pub record_model: String,
    pub record_since: DateTime<Utc>,
    pub rows_total: i64,
    pub rows_other_model: i64,
    pub rows_owed: i64,
}

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn vector_model_rows(self) -> Result<Vec<VectorModelRow>, PersistError> {
        crate::metrics::time_db("vector_model_rows", async move {
            Ok(sqlx::query_as!(
                VectorModelRow,
                r#"SELECT table_name AS "table_name!", record_model AS "record_model!",
                          record_since AS "record_since!", rows_total AS "rows_total!",
                          rows_other_model AS "rows_other_model!", rows_owed AS "rows_owed!"
                     FROM state.vector_models
                    ORDER BY table_name"#
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn set_record_knowledge_keys(
        self,
        id: i64,
        keys: &[String],
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("set_record_knowledge_keys", async move {
            let r = sqlx::query!(
                "UPDATE memory.semantic_embedders
                    SET knowledge_model_keys = $2
                  WHERE id = $1 AND knowledge_model_keys IS DISTINCT FROM $2",
                id,
                keys,
            )
            .execute(&self.pool)
            .await?;
            Ok(r.rows_affected() > 0)
        })
        .await
    }
}
