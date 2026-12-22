use std::path::Path;

use uuid::Uuid;

use super::locate::location_project;
use super::place::{Expected, PlacementSource};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::workspace::git_repo_folder::{
    KnownFolder, RepositoryFolder, project_of_same_folder, repository_folder_bounded,
};

const UNNAMED_FOLDER: &str = "folder of repositories";
const ORIGINS_NEEDED: usize = 2;

impl PersistHandle {
    pub(super) async fn folder_location(
        &self,
        machine: Uuid,
        cwd: &str,
    ) -> Result<Option<Expected>, PersistError> {
        let Some(folder) = repository_folder_bounded(Path::new(cwd)).await else {
            return Ok(None);
        };
        let root = folder.root.to_string_lossy();
        if let Some(location) = self.location_already_at(machine, &root).await? {
            return Ok(Some(Expected {
                location,
                source: PlacementSource::Location,
            }));
        }
        let project = self.project_of_folder(machine, &root, &folder).await?;
        let added = self
            .add_location_holding(project, machine, &root, Some(&folder.origins))
            .await?;
        let location = match added.location() {
            Some(location) => Some(location),
            None => self.location_at(machine, &root).await?,
        };
        Ok(location.map(|location| Expected {
            location,
            source: PlacementSource::Folder,
        }))
    }

    async fn location_already_at(
        &self,
        machine: Uuid,
        root: &str,
    ) -> Result<Option<Uuid>, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT location_uuid FROM projects.locations
              WHERE machine_uuid = $1 AND rtrim(root_path, '/') = $2
                AND gone_at IS NULL AND repository_origins IS NULL
              ORDER BY location_uuid LIMIT 1",
            machine,
            root,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    async fn project_of_folder(
        &self,
        machine: Uuid,
        root: &str,
        folder: &RepositoryFolder,
    ) -> Result<i64, PersistError> {
        if let Some(location) = self.location_at(machine, root).await?
            && let Some(located) = location_project(self.pool(), location).await?
        {
            return Ok(located.project_id);
        }
        let known = self.folders_sharing_repositories(&folder.origins).await?;
        if let Some(project) = project_of_same_folder(&folder.origins, &known) {
            return Ok(project);
        }
        let name = folder
            .root
            .file_name()
            .map_or(UNNAMED_FOLDER.into(), |name| name.to_string_lossy());
        let key = folder_key(machine, root, &folder.origins);
        let uuid = Uuid::new_v5(&Uuid::NAMESPACE_URL, key.as_bytes());
        Ok(self.define_knowledge_project(&name, uuid).await?.id)
    }

    async fn folders_sharing_repositories(
        &self,
        origins: &[String],
    ) -> Result<Vec<KnownFolder>, PersistError> {
        Ok(sqlx::query_as!(
            KnownFolder,
            r#"SELECT COALESCE(p.merged_into_id, p.id) AS "project_id!",
                      l.repository_origins AS "origins!"
                 FROM projects.locations l
                 JOIN projects.projects p ON p.id = l.project_id
                WHERE l.repository_origins && $1
                  AND NOT starts_with(p.project_path, 'machine:')"#,
            origins,
        )
        .fetch_all(self.pool())
        .await?)
    }
}

fn folder_key(machine: Uuid, root: &str, origins: &[String]) -> String {
    if origins.len() >= ORIGINS_NEEDED {
        return format!("folder:{}", origins.join(" "));
    }
    format!("folder:{machine}:{root}")
}
