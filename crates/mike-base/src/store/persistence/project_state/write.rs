use uuid::Uuid;

use super::ProjectState;
use super::is_transient_folder;
use super::select::Selection;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddedLocation {
    Added(Uuid),
    Existing(Uuid),
    TransientRefused,
    HeldByOtherProject,
}

impl AddedLocation {
    pub fn location(self) -> Option<Uuid> {
        match self {
            Self::Added(location) | Self::Existing(location) => Some(location),
            Self::TransientRefused | Self::HeldByOtherProject => None,
        }
    }
}

impl PersistHandle {
    pub async fn add_location(
        &self,
        project_id: i64,
        machine: Uuid,
        root: &str,
    ) -> Result<AddedLocation, PersistError> {
        self.add_location_holding(project_id, machine, root, None)
            .await
    }

    pub(super) async fn add_location_holding(
        &self,
        project_id: i64,
        machine: Uuid,
        root: &str,
        repositories: Option<&[String]>,
    ) -> Result<AddedLocation, PersistError> {
        let root = root.trim_end_matches('/');
        if root.is_empty() || is_transient_folder(root) {
            tracing::debug!(root, "project state: a transient folder is not a location");
            return Ok(AddedLocation::TransientRefused);
        }
        let mut connection = self.pool().acquire().await?;
        crate::store::persistence::project_placement::require_joined(&mut connection, machine)
            .await?;
        drop(connection);
        let added = self
            .insert_location(project_id, machine, root, repositories)
            .await?;
        if let AddedLocation::Added(location) = added {
            self.after_location_added(location, machine).await?;
        }
        Ok(added)
    }

    async fn insert_location(
        &self,
        project_id: i64,
        machine: Uuid,
        root: &str,
        repositories: Option<&[String]>,
    ) -> Result<AddedLocation, PersistError> {
        let row = sqlx::query!(
            r#"WITH existing AS (
                 SELECT location_uuid, project_id FROM projects.locations
                  WHERE machine_uuid = $2 AND rtrim(root_path, '/') = $3
                  ORDER BY gone_at IS NULL DESC, last_seen DESC
                  LIMIT 1
               ), inserted AS (
                 INSERT INTO projects.locations
                        (project_id, machine_uuid, root_path, repository_origins)
                 SELECT $1, $2, $3, $4 WHERE NOT EXISTS (SELECT 1 FROM existing)
                 ON CONFLICT (machine_uuid, root_path) DO NOTHING
                 RETURNING location_uuid
               )
               SELECT (SELECT location_uuid FROM inserted) AS inserted,
                      (SELECT location_uuid FROM existing) AS existing,
                      (SELECT project_id FROM existing) AS existing_project"#,
            project_id,
            machine,
            root,
            repositories,
        )
        .fetch_one(self.pool())
        .await?;
        if let Some(location) = row.inserted {
            return Ok(AddedLocation::Added(location));
        }
        let (Some(location), Some(owner)) = (row.existing, row.existing_project) else {
            return Ok(AddedLocation::HeldByOtherProject);
        };
        if !self.same_project(owner, project_id).await? {
            return Ok(AddedLocation::HeldByOtherProject);
        }
        if self.touch_location(location, repositories).await? {
            self.after_location_added(location, machine).await?;
        }
        Ok(AddedLocation::Existing(location))
    }

    async fn after_location_added(
        &self,
        location: Uuid,
        machine: Uuid,
    ) -> Result<(), PersistError> {
        if self.host_machine() != Some(machine) {
            return Ok(());
        }
        self.reload_location_index().await?;
        self.replace_under_location(location).await?;
        Ok(())
    }

    async fn same_project(&self, a: i64, b: i64) -> Result<bool, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(DISTINCT COALESCE(merged_into_id, id)) = 1 AS "same!"
                 FROM projects.projects WHERE id = ANY($1)"#,
            &[a, b][..],
        )
        .fetch_one(self.pool())
        .await?)
    }

    async fn touch_location(
        &self,
        location: Uuid,
        repositories: Option<&[String]>,
    ) -> Result<bool, PersistError> {
        let changed = sqlx::query_scalar!(
            r#"UPDATE projects.locations l
                  SET last_seen = now(), gone_at = NULL, repository_origins = $2
                 FROM projects.locations before
                WHERE l.location_uuid = $1 AND before.location_uuid = l.location_uuid
            RETURNING (before.gone_at IS NOT NULL
                       OR before.repository_origins IS DISTINCT FROM l.repository_origins)
                      AS "changed!""#,
            location,
            repositories,
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(changed.unwrap_or(false))
    }

    pub async fn rename_project(
        &self,
        selector: &str,
        machine: Option<Uuid>,
        name: Option<&str>,
    ) -> Result<ProjectState, Selection> {
        let id = self.select_project_id(selector, machine).await?;
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        sqlx::query!(
            "UPDATE projects.projects SET custom_name = $2
              WHERE id = $1 AND custom_name IS DISTINCT FROM $2",
            id,
            name,
        )
        .execute(self.pool())
        .await?;
        self.project_state(id)
            .await?
            .ok_or(Selection::Unknown { near: vec![] })
    }

    pub async fn project_by_display_key(&self, path: &str) -> Result<Option<i64>, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT COALESCE(merged_into_id, id) AS "id!" FROM projects.projects
                WHERE project_path = rtrim($1, '/')"#,
            path,
        )
        .fetch_optional(self.pool())
        .await?)
    }
}
