use super::WorkThreadError;
use super::validate::invalid;
use crate::store::persistence::project_identity::ProjectIdentity;
use crate::store::persistence::project_state::Selection;

impl crate::store::persistence::launch_repo::LaunchDb<'_> {
    pub async fn resolve_work_thread_project(
        self,
        selector: &str,
    ) -> Result<Option<ProjectIdentity>, WorkThreadError> {
        let selector = selector.trim();
        let id = match self.select_project_id(selector, self.host_machine()).await {
            Ok(id) => id,
            Err(Selection::Unknown { .. }) => return Ok(None),
            Err(Selection::Db(error)) => return Err(error.into()),
            Err(ambiguous) => {
                return Err(invalid(format!(
                    "project `{selector}`: {ambiguous}; use its project UUID"
                )));
            }
        };
        let row = sqlx::query!(
            "SELECT id, project_uuid, project_path FROM projects.projects WHERE id = $1",
            id,
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(row.map(|row| ProjectIdentity {
            id: row.id,
            project_uuid: row.project_uuid,
            project_path: row.project_path,
        }))
    }
}
