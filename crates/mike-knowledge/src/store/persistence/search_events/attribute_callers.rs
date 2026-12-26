use crate::store::persistence::PersistError;

pub const ATTRIBUTE_BATCH: i64 = 250;
pub const ATTRIBUTE_WITHIN_SECS: f64 = 86_400.0;
pub const TOOL_CALL_LEAD_SECS: f64 = 60.0;
pub const ASKED_WITHIN_SECS: f64 = 600.0;
pub const LONGEST_REQUEST_SECS: f64 = 3_600.0;
pub const CLOCK_DRIFT_SECS: f64 = 2.0;

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn attribute_search_callers(self) -> Result<u64, PersistError> {
        self.attribute_search_callers_within(ATTRIBUTE_BATCH, ATTRIBUTE_WITHIN_SECS)
            .await
    }

    pub async fn attribute_search_callers_within(
        self,
        batch: i64,
        within_secs: f64,
    ) -> Result<u64, PersistError> {
        self.attribute(batch, within_secs, None).await
    }

    pub async fn attribute_search_caller(self, event: i64) -> Result<bool, PersistError> {
        let changed = self
            .attribute(1, ATTRIBUTE_WITHIN_SECS, Some(event))
            .await?;
        Ok(changed > 0)
    }

    async fn attribute(
        self,
        batch: i64,
        within_secs: f64,
        event: Option<i64>,
    ) -> Result<u64, PersistError> {
        let rows = sqlx::query_file_scalar!(
            "src/store/persistence/search_events/attribute_callers.sql",
            batch,
            within_secs,
            TOOL_CALL_LEAD_SECS,
            ASKED_WITHIN_SECS,
            event,
            LONGEST_REQUEST_SECS,
            CLOCK_DRIFT_SECS,
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows.len() as u64)
    }
}
