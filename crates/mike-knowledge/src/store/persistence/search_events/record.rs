use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::store::persistence::PersistError;

pub struct NewSearchEvent<'a> {
    pub caller: Option<Uuid>,
    pub asked_at: DateTime<Utc>,
    pub tool: &'a str,
    pub query: &'a str,
    pub kind_filter: Option<&'a str>,
    pub returned: &'a Value,
    pub rerank_state: &'a str,
}

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn record_search_event(
        self,
        event: &NewSearchEvent<'_>,
    ) -> Result<i64, PersistError> {
        let id = sqlx::query_file_scalar!(
            "src/store/persistence/search_events/record.sql",
            event.caller,
            event.asked_at,
            event.tool,
            event.query,
            event.kind_filter,
            event.returned,
            event.rerank_state,
        )
        .fetch_one(self.pool())
        .await?;
        self.attribute_search_caller(id).await?;
        Ok(id)
    }

    pub async fn note_search_decision(self, id: i64, search: Uuid) -> Result<(), PersistError> {
        crate::metrics::time_db("note_search_decision", async move {
            sqlx::query("UPDATE memory.search_events SET decided_as = $2 WHERE id = $1")
                .bind(id)
                .bind(search)
                .execute(self.pool())
                .await?;
            Ok(())
        })
        .await
    }
}
