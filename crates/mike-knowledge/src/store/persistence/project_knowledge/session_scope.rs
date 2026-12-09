use crate::store::persistence::PersistError;
use uuid::Uuid;

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn resolve_lesson_project(
        self,
        session: &str,
        path: &str,
    ) -> Result<i64, PersistError> {
        if let Ok(uuid) = session.parse::<Uuid>() {
            let project = sqlx::query_scalar!(
                "SELECT project_id FROM sessions.sessions WHERE session_uuid = $1 AND (location_uuid IS NOT NULL OR project_resolution = 'operator')",
                uuid,
            )
            .fetch_optional(self.pool())
            .await?;
            if let Some(project) = project {
                return Ok(project);
            }
        }
        self.select_project_id(path, self.host_machine())
            .await
            .map_err(|selection| super::project_select::selection_error(path, selection))
    }
}
