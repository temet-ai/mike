use uuid::Uuid;

use serde::Serialize;

use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Serialize)]
pub struct ProjectIdentity {
    pub id: i64,
    pub project_uuid: Uuid,
    pub project_path: String,
}

pub(crate) fn invalid(message: &str) -> PersistError {
    PersistError::DataInvariant(message.to_string())
}

impl PersistHandle {
    pub async fn project_for_location(
        &self,
        location: Uuid,
    ) -> Result<ProjectIdentity, PersistError> {
        sqlx::query_as!(
            ProjectIdentity,
            "SELECT live.id, live.project_uuid, live.project_path FROM projects.locations l
               JOIN projects.projects p ON p.id = l.project_id
               JOIN projects.projects live ON live.id = COALESCE(p.merged_into_id, p.id)
              WHERE l.location_uuid = $1",
            location,
        )
        .fetch_optional(self.pool())
        .await?
        .ok_or_else(|| invalid("Unknown project location"))
    }

    pub async fn project_identity(&self, id: i64) -> Result<Option<ProjectIdentity>, PersistError> {
        Ok(sqlx::query_as!(
            ProjectIdentity,
            "SELECT id, project_uuid, project_path FROM projects.projects WHERE id = $1",
            id,
        )
        .fetch_optional(self.pool())
        .await?)
    }
}
