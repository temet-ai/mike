use super::{PersistError, PersistHandle};
use super::{messages, rehydrate};

pub fn operation_for_tool(tool_name: &str) -> Option<&'static str> {
    match tool_name {
        "Read" => Some("read"),
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => Some("write"),
        "Bash" => Some("exec"),
        "Grep" | "Glob" | "WebSearch" => Some("search"),
        "WebFetch" => Some("fetch"),
        "Agent" => Some("dispatch"),
        _ => None,
    }
}

impl PersistHandle {
    pub async fn fetch_accumulated_text_for_request(
        &self,
        request_id: i64,
    ) -> Result<Option<String>, PersistError> {
        crate::metrics::time_db(
            "fetch_accumulated_text_for_request",
            rehydrate::fetch_accumulated_text_for_request(&self.pool, request_id),
        )
        .await
    }
    pub async fn fetch_stream_blocks_for_request(
        &self,
        request_id: i64,
    ) -> Result<Vec<crate::store::models::PersistedStreamBlockRow>, PersistError> {
        crate::metrics::time_db(
            "fetch_stream_blocks_for_request",
            rehydrate::fetch_stream_blocks_for_request(&self.pool, request_id),
        )
        .await
    }
    pub async fn fetch_request_deltas_by_id(
        &self,
        request_id: i64,
        session_db_id: i64,
    ) -> Result<Vec<messages::PersistedDeltaRow>, PersistError> {
        crate::metrics::time_db(
            "fetch_request_deltas_by_id",
            messages::fetch_request_deltas_by_id(&self.pool, request_id, session_db_id),
        )
        .await
    }
    pub async fn resolve_session_db_id(
        &self,
        session_uuid: &str,
    ) -> Result<Option<i64>, PersistError> {
        let Ok(session_uuid) = session_uuid.parse::<uuid::Uuid>() else {
            return Ok(None);
        };
        self.session_row_id(session_uuid).await
    }
    pub async fn mark_session_prompt_altered(&self, session_id: &str) -> Result<(), PersistError> {
        crate::metrics::time_db("mark_session_prompt_altered", async move {
            let Some(session_db_id) = self.resolve_session_db_id(session_id).await? else {
                return Ok(());
            };
            sqlx::query!(
                "UPDATE system_prompts.session_prompts
                 SET altered = true
                 WHERE session_id = $1
                   AND lane = 'main'
                   AND altered = false",
                session_db_id,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
    pub async fn mark_session_prompt_alteration_used(
        &self,
        session_id: &str,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("mark_session_prompt_alteration_used", async move {
            let Some(session_db_id) = self.resolve_session_db_id(session_id).await? else {
                return Ok(());
            };
            sqlx::query!(
                "UPDATE system_prompts.session_prompts
                 SET alteration_used = true
                 WHERE session_id = $1
                   AND lane = 'main'
                   AND alteration_used = false",
                session_db_id,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
    pub async fn fetch_predecessor_request_id(
        &self,
        session_db_id: i64,
        created_at: chrono::DateTime<chrono::Utc>,
        agent_instance_id: Option<i64>,
    ) -> Result<Option<i64>, PersistError> {
        crate::metrics::time_db(
            "fetch_predecessor_request_id",
            rehydrate::fetch_predecessor_request_id(
                &self.pool,
                session_db_id,
                created_at,
                agent_instance_id,
            ),
        )
        .await
    }
    pub async fn fetch_request_number(
        &self,
        request_id: u64,
    ) -> Result<Option<rehydrate::RequestNumbering>, PersistError> {
        crate::metrics::time_db(
            "fetch_request_number",
            rehydrate::fetch_request_number(&self.pool, request_id),
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operation_for_tool_canonical_map() {
        const CASES: &[(&str, Option<&str>)] = &[
            ("Read", Some("read")),
            ("Write", Some("write")),
            ("Edit", Some("write")),
            ("MultiEdit", Some("write")),
            ("NotebookEdit", Some("write")),
            ("Bash", Some("exec")),
            ("Grep", Some("search")),
            ("Glob", Some("search")),
            ("WebSearch", Some("search")),
            ("WebFetch", Some("fetch")),
            ("Agent", Some("dispatch")),
            ("SomeUnknownTool", None),
            ("mcp__my_server__my_tool", None),
            ("TaskCreate", None),
            ("TodoWrite", None),
            ("", None),
        ];
        for (tool_name, expected) in CASES {
            assert_eq!(
                operation_for_tool(tool_name),
                *expected,
                "operation_for_tool({tool_name:?})"
            );
        }
    }
}
