use uuid::Uuid;

use crate::store::persistence::PersistError;
use crate::store::persistence::proxy_repo::ProxyDb;

impl ProxyDb<'_> {
    pub async fn codex_prompt_of_newest_turn(
        &self,
        session: Uuid,
    ) -> Result<Option<(String, String)>, PersistError> {
        let row = sqlx::query!(
            r#"SELECT r.human_prompt,
                      jsonb_path_query_first(
                          r.request_headers,
                          'strict $[*]?(@[0] == "x-codex-turn-metadata")[1]') #>> '{}' AS metadata
                 FROM memory.operator_turns t
                 JOIN sessions.sessions s ON s.id = t.session_id
                 JOIN requests.requests r ON r.id = t.start_request_id
                WHERE s.session_uuid = $1
                ORDER BY t.created_at DESC, t.id DESC
                LIMIT 1"#,
            session,
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(row.and_then(|row| {
            let metadata: serde_json::Value = serde_json::from_str(&row.metadata?).ok()?;
            let turn = metadata.get("turn_id")?.as_str()?.to_owned();
            Some((turn, row.human_prompt))
        }))
    }
}
