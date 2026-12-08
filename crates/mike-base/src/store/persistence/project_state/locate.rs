use uuid::Uuid;

use super::LocatedPath;
use crate::store::persistence::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn locate_path(
        &self,
        machine: Uuid,
        path: &str,
    ) -> Result<Option<LocatedPath>, PersistError> {
        locate_within(self.pool(), machine, path, None).await
    }

    pub async fn locate_path_within(
        &self,
        machine: Uuid,
        path: &str,
        floor: Option<&str>,
    ) -> Result<Option<LocatedPath>, PersistError> {
        locate_within(self.pool(), machine, path, floor).await
    }

    pub async fn machine_uuid_by_name_or_uuid(
        &self,
        machine: &str,
    ) -> Result<Option<Uuid>, PersistError> {
        if let Ok(uuid) = Uuid::parse_str(machine) {
            return Ok(Some(uuid));
        }
        Ok(sqlx::query_scalar!(
            "SELECT machine_uuid FROM projects.machines WHERE lower(name) = lower($1)",
            machine,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn folder_holds_projects(
        &self,
        machine: Uuid,
        folder: &str,
    ) -> Result<bool, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT projects.folder_holds_projects($1, $2) AS "held!""#,
            machine,
            folder,
        )
        .fetch_one(self.pool())
        .await?)
    }
}

pub async fn locate_within<'e, E>(
    executor: E,
    machine: Uuid,
    path: &str,
    floor: Option<&str>,
) -> Result<Option<LocatedPath>, PersistError>
where
    E: sqlx::PgExecutor<'e>,
{
    Ok(sqlx::query_as!(
        LocatedPath,
        r#"SELECT l.location_uuid, live.id AS project_id, live.project_uuid,
                  l.root_path, COALESCE(live.custom_name, live.display_name) AS "name!",
                  projects.location_holds_projects(l.location_uuid) AS "holds_projects!"
             FROM projects.locations l
             JOIN projects.projects p ON p.id = l.project_id
             JOIN projects.projects live ON live.id = COALESCE(p.merged_into_id, p.id)
            WHERE l.location_uuid = projects.deepest_location($1, $2, $3)"#,
        machine,
        path,
        floor,
    )
    .fetch_optional(executor)
    .await?)
}

pub async fn location_project<'e, E>(
    executor: E,
    location: Uuid,
) -> Result<Option<LocatedPath>, PersistError>
where
    E: sqlx::PgExecutor<'e>,
{
    Ok(sqlx::query_as!(
        LocatedPath,
        r#"SELECT l.location_uuid, live.id AS project_id, live.project_uuid,
                  l.root_path, COALESCE(live.custom_name, live.display_name) AS "name!",
                  projects.location_holds_projects(l.location_uuid) AS "holds_projects!"
             FROM projects.locations l
             JOIN projects.projects p ON p.id = l.project_id
             JOIN projects.projects live ON live.id = COALESCE(p.merged_into_id, p.id)
            WHERE l.location_uuid = $1"#,
        location,
    )
    .fetch_optional(executor)
    .await?)
}
