use uuid::Uuid;

use super::{PersistError, PersistHandle};

pub const MACHINE_PROJECT_PREFIX: &str = "machine:";

pub fn machine_project_path(machine: Uuid) -> String {
    format!("{MACHINE_PROJECT_PREFIX}{machine}")
}

impl PersistHandle {
    pub async fn ensure_machine_home_location(
        &self,
        machine: Uuid,
        root: &str,
    ) -> Result<Option<Uuid>, PersistError> {
        let project = sqlx::query_scalar!(
            r#"WITH m AS (
                 SELECT name FROM projects.machines WHERE machine_uuid = $1
               )
               INSERT INTO projects.projects (project_path, display_name, first_seen, last_seen)
               SELECT $2, m.name || ' home', now(), now() FROM m
               ON CONFLICT (project_path) DO UPDATE SET last_seen = now()
               RETURNING COALESCE(merged_into_id, id) AS "id!""#,
            machine,
            machine_project_path(machine),
        )
        .fetch_optional(self.pool())
        .await?;
        let Some(project) = project else {
            return Ok(None);
        };
        Ok(self.add_location(project, machine, root).await?.location())
    }
}

#[cfg(test)]
#[path = "machine_home_db_tests.rs"]
mod db_tests;
