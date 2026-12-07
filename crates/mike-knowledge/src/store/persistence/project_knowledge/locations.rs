use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::invalid;
use crate::store::persistence::PersistError;
use crate::store::persistence::project_state::write::AddedLocation;

pub use crate::store::persistence::project_identity::ProjectIdentity;

#[derive(Deserialize)]
pub struct LocationInput {
    pub project: String,
    pub machine_uuid: Uuid,
    pub machine_name: String,
    pub root_path: String,
}

impl crate::store::persistence::knowledge_repo::KnowledgeDb<'_> {
    pub async fn list_project_locations(self, include_all: bool) -> Result<Value, PersistError> {
        let rows = sqlx::query_scalar!(
            r#"SELECT jsonb_build_object('project_uuid', p.project_uuid,
               'project_id', p.id, 'name', COALESCE(p.custom_name, p.display_name),
               'project_path', p.project_path, 'locations',
               COALESCE(jsonb_agg(jsonb_build_object('location_uuid', l.location_uuid,
                 'machine_uuid', l.machine_uuid, 'machine_name', m.name,
                 'root_path', l.root_path, 'last_seen', l.last_seen,
                 'worktree_of', l.parent_location_uuid,
                 'gone', l.gone_at IS NOT NULL, 'gone_at', l.gone_at)
                 ORDER BY m.name, COALESCE(pl.root_path, l.root_path),
                          l.parent_location_uuid IS NOT NULL, l.root_path, l.location_uuid)
                 FILTER (WHERE l.location_uuid IS NOT NULL), '[]'::jsonb)) AS "project!"
             FROM projects.projects p
             LEFT JOIN projects.locations l ON l.project_id = p.id
             LEFT JOIN projects.locations pl ON pl.location_uuid = l.parent_location_uuid
             LEFT JOIN projects.machines m ON m.machine_uuid = l.machine_uuid
             WHERE p.project_path <> '(no project)' AND p.merged_into_id IS NULL
             GROUP BY p.id ORDER BY p.id"#,
        )
        .fetch_all(self.pool())
        .await?;
        let rows = super::location_view::nest_worktrees(rows);
        Ok(if include_all {
            super::location_view::full_view(rows)
        } else {
            super::location_view::default_view(rows)
        })
    }

    pub async fn register_project_location(
        self,
        input: &LocationInput,
    ) -> Result<Value, PersistError> {
        if input.machine_name.trim().is_empty() || input.root_path.trim().is_empty() {
            return Err(invalid("Machine name and root path must not be empty"));
        }
        let project = self.select_knowledge_project(&input.project).await?;
        sqlx::query!(
            "INSERT INTO projects.machines(machine_uuid, name) VALUES ($1, $2)
            ON CONFLICT(machine_uuid) DO UPDATE SET name = EXCLUDED.name",
            input.machine_uuid,
            &input.machine_name
        )
        .execute(self.pool())
        .await?;
        let location = match self
            .add_location(project.id, input.machine_uuid, &input.root_path)
            .await?
        {
            AddedLocation::Added(location) | AddedLocation::Existing(location) => location,
            AddedLocation::TransientRefused => {
                return Err(invalid("A temporary folder cannot be a project location"));
            }
            AddedLocation::HeldByOtherProject => {
                return Err(invalid("Location belongs to another project"));
            }
        };
        Ok(serde_json::json!({"project_uuid": project.project_uuid,
            "location_uuid": location, "project_path": project.project_path}))
    }
}
