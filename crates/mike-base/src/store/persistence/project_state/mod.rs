use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

mod adopt;
pub mod checks;
mod folder;
pub mod locate;
pub mod location_index;
pub mod missed;
pub mod place;
mod read;
pub mod refresh;
pub mod replace;
pub mod select;
pub mod session_map;
pub mod sessions;
pub mod stale;
pub mod transient;
pub mod unresolved;
pub mod write;

pub use crate::workspace::instruction_files::{InstructionFile, InstructionKind};
pub use checks::{CheckCommand, CheckKind, CheckSetter, ProjectChecks};
pub use location_index::{IndexedLocation, LocationIndex};
pub use place::{Placement, PlacementSource};
pub use select::Selection;
pub use session_map::SessionPlaceMap;
pub use transient::{home_takes_folder, is_transient_folder};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectState {
    pub id: i64,
    pub project_uuid: Uuid,
    pub name: String,
    pub project_path: String,
    pub pinned: bool,
    pub ttl_seconds: Option<i64>,
    pub locations: Vec<LocationState>,
    pub checks: ProjectChecks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocationState {
    pub location_uuid: Uuid,
    pub machine_uuid: Uuid,
    pub machine_name: String,
    pub root_path: String,
    pub parent_location_uuid: Option<Uuid>,
    pub gone_at: Option<DateTime<Utc>>,
    pub holds_projects: bool,
    pub default_branch: Option<String>,
    pub instruction_files: Vec<InstructionFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocatedPath {
    pub location_uuid: Uuid,
    pub project_id: i64,
    pub project_uuid: Uuid,
    pub root_path: String,
    pub name: String,
    pub holds_projects: bool,
}

pub const SENTINEL_PATH: &str = super::SENTINEL_PROJECT_PATH;

pub async fn mark_scope_writer(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('mike.scope_writer', 'project_state', true)")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl super::PersistHandle {
    pub async fn sentinel_project_id(&self) -> Result<i64, super::PersistError> {
        sentinel_project_id(self.pool()).await
    }
}

pub async fn sentinel_project_id<'e, E>(executor: E) -> Result<i64, super::PersistError>
where
    E: sqlx::PgExecutor<'e>,
{
    sqlx::query_scalar!(
        "SELECT id FROM projects.projects WHERE project_path = $1",
        SENTINEL_PATH
    )
    .fetch_optional(executor)
    .await?
    .ok_or_else(|| {
        super::PersistError::DataInvariant(
            "the (no project) sentinel is missing; its migration seeds it".to_string(),
        )
    })
}

#[cfg(test)]
#[path = "fixture.rs"]
pub(crate) mod fixture;
#[cfg(test)]
mod unresolved_function_db_tests;

#[cfg(test)]
#[path = "locate_db_tests.rs"]
mod locate_db_tests;

#[cfg(test)]
#[path = "select_db_tests.rs"]
mod select_db_tests;

#[cfg(test)]
#[path = "place_db_tests.rs"]
mod place_db_tests;

#[cfg(test)]
#[path = "folder_db_tests.rs"]
mod folder_db_tests;
#[cfg(test)]
#[path = "holding_repository_db_tests.rs"]
mod holding_repository_db_tests;

#[cfg(test)]
#[path = "missed_db_tests.rs"]
mod missed_db_tests;

#[cfg(test)]
#[path = "replace_db_tests.rs"]
mod replace_db_tests;

#[cfg(test)]
#[path = "threads_follow_db_tests.rs"]
mod threads_follow_db_tests;

#[cfg(test)]
#[path = "history_db_tests.rs"]
mod history_db_tests;

#[cfg(test)]
#[path = "stub_db_tests.rs"]
mod stub_db_tests;

#[cfg(test)]
#[path = "checks_db_tests.rs"]
mod checks_db_tests;

#[cfg(test)]
#[path = "stage_b_db_tests.rs"]
mod stage_b_db_tests;
