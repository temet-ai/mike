use uuid::Uuid;

use crate::store::persistence::project_identity::{ProjectIdentity, invalid};
use crate::store::persistence::{PersistError, PersistHandle};

pub struct UnplacedProject {
    pub id: i64,
    pub project_path: String,
    pub has_sessions: bool,
}

pub struct MachineLocationRoot {
    pub root_path: String,
    pub project_id: i64,
}

impl PersistHandle {
    pub async fn set_location_origin(
        &self,
        location: Uuid,
        origin: &str,
    ) -> Result<(), PersistError> {
        sqlx::query!(
            "UPDATE projects.locations SET origin_url = $2
             WHERE location_uuid = $1 AND origin_url IS DISTINCT FROM $2",
            location,
            origin,
        )
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn project_ids_for_origin(&self, origin: &str) -> Result<Vec<i64>, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT DISTINCT COALESCE(p.merged_into_id, p.id) AS "project_id!"
             FROM projects.locations l JOIN projects.projects p ON p.id = l.project_id
             WHERE l.origin_url = $1"#,
            origin,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn unplaced_projects(&self) -> Result<Vec<UnplacedProject>, PersistError> {
        Ok(sqlx::query_as!(
            UnplacedProject,
            r#"SELECT p.id, p.project_path,
                    EXISTS (SELECT 1 FROM sessions.sessions s WHERE s.project_id = p.id) AS "has_sessions!"
               FROM projects.projects p
             WHERE p.merged_into_id IS NULL AND left(p.project_path, 1) = '/'
               AND NOT EXISTS (SELECT 1 FROM projects.locations l WHERE l.project_id = p.id)
             ORDER BY p.id"#,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn project_uuid_of(&self, project_id: i64) -> Result<Option<Uuid>, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT project_uuid FROM projects.projects WHERE id = $1",
            project_id,
        )
        .fetch_optional(self.pool())
        .await?)
    }

    pub async fn define_knowledge_project(
        &self,
        name: &str,
        uuid: Uuid,
    ) -> Result<ProjectIdentity, PersistError> {
        if name.trim().is_empty() {
            return Err(invalid("Project name must not be empty"));
        }
        let row = sqlx::query_as!(
            ProjectIdentity,
            "INSERT INTO projects.projects(project_uuid, project_path, display_name, custom_name)
             VALUES ($1, $2, $3, $3) ON CONFLICT(project_uuid)
             DO UPDATE SET last_seen = now()
             RETURNING id, project_uuid, project_path",
            uuid,
            format!("mike:{uuid}"),
            name,
        )
        .fetch_one(self.pool())
        .await?;
        Ok(row)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct MachineLocation {
    pub location_uuid: Uuid,
    pub root_path: String,
    pub origin_url: Option<String>,
}

impl PersistHandle {
    pub async fn machine_joined(&self, machine: Uuid) -> Result<bool, PersistError> {
        let mut connection = self.pool().acquire().await?;
        match require_joined(&mut connection, machine).await {
            Ok(()) => Ok(true),
            Err(PersistError::MachineNotJoined(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

pub async fn require_joined(
    connection: &mut sqlx::PgConnection,
    machine: Uuid,
) -> Result<(), PersistError> {
    let joined = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM projects.machines WHERE machine_uuid = $1) AS "joined!""#,
        machine,
    )
    .fetch_one(connection)
    .await?;
    if joined {
        Ok(())
    } else {
        Err(PersistError::MachineNotJoined(machine))
    }
}
