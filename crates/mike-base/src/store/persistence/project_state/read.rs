use std::collections::HashMap;

use uuid::Uuid;

use super::{InstructionFile, InstructionKind, LocationState, ProjectState};
use crate::store::persistence::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn project_state(&self, id: i64) -> Result<Option<ProjectState>, PersistError> {
        let Some(row) = sqlx::query!(
            r#"SELECT p.id, p.project_uuid, COALESCE(p.custom_name, p.display_name) AS "name!",
                      p.project_path, p.pinned,
                      EXTRACT(EPOCH FROM p.ttl_override)::bigint AS ttl_seconds
                 FROM projects.projects p
                WHERE p.id = (SELECT COALESCE(merged_into_id, id) FROM projects.projects WHERE id = $1)"#,
            id,
        )
        .fetch_optional(self.pool())
        .await?
        else {
            return Ok(None);
        };
        let locations = self.project_locations(row.id).await?;
        let checks = self.project_checks(row.id).await?;
        Ok(Some(ProjectState {
            id: row.id,
            project_uuid: row.project_uuid,
            name: row.name,
            project_path: row.project_path,
            pinned: row.pinned,
            ttl_seconds: row.ttl_seconds,
            locations,
            checks,
        }))
    }

    pub async fn project_locations(&self, id: i64) -> Result<Vec<LocationState>, PersistError> {
        let rows = sqlx::query!(
            r#"SELECT l.location_uuid, l.machine_uuid, m.name AS machine_name, l.root_path,
                      l.parent_location_uuid, l.gone_at, l.default_branch,
                      projects.location_holds_projects(l.location_uuid) AS "holds_projects!"
                 FROM projects.locations l
                 JOIN projects.machines m ON m.machine_uuid = l.machine_uuid
                WHERE l.project_id = $1
                ORDER BY m.name, l.root_path"#,
            id,
        )
        .fetch_all(self.pool())
        .await?;
        let mut files = self.project_instruction_files(id).await?;
        Ok(rows
            .into_iter()
            .map(|row| LocationState {
                instruction_files: files.remove(&row.location_uuid).unwrap_or_default(),
                location_uuid: row.location_uuid,
                machine_uuid: row.machine_uuid,
                machine_name: row.machine_name,
                root_path: row.root_path,
                parent_location_uuid: row.parent_location_uuid,
                gone_at: row.gone_at,
                holds_projects: row.holds_projects,
                default_branch: row.default_branch,
            })
            .collect())
    }

    async fn project_instruction_files(
        &self,
        id: i64,
    ) -> Result<HashMap<Uuid, Vec<InstructionFile>>, PersistError> {
        let rows = sqlx::query!(
            r#"SELECT f.location_uuid, f.rel_path, f.kind, f.sha256, f.bytes
                 FROM projects.location_instruction_files f
                 JOIN projects.locations l ON l.location_uuid = f.location_uuid
                WHERE l.project_id = $1
                ORDER BY f.location_uuid, f.rel_path COLLATE "C""#,
            id,
        )
        .fetch_all(self.pool())
        .await?;
        let mut by_location: HashMap<Uuid, Vec<InstructionFile>> = HashMap::new();
        for row in rows {
            let Some(kind) = InstructionKind::from_db(&row.kind) else {
                continue;
            };
            by_location
                .entry(row.location_uuid)
                .or_default()
                .push(InstructionFile {
                    rel_path: row.rel_path,
                    kind,
                    sha256: row.sha256,
                    bytes: row.bytes,
                });
        }
        Ok(by_location)
    }
}
