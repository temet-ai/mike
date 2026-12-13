use chrono::{DateTime, Utc};

use super::RegisteredWorkspaceSession;
use crate::store::persistence::session_tree::{Admission, Sighting, place_admitted};
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) async fn registration_project(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    session_id: i64,
    machine: Option<uuid::Uuid>,
    path: Option<&str>,
) -> Result<i64, PersistError> {
    let assigned = sqlx::query!(
        "SELECT project_id, project_resolution, location_uuid FROM sessions.sessions WHERE id = $1",
        session_id,
    )
    .fetch_one(&mut **tx)
    .await?;
    let unplaced = assigned.location_uuid.is_none()
        && matches!(assigned.project_resolution.as_str(), "unresolved" | "git");
    let (Some(machine), Some(path), true) = (machine, path, unplaced) else {
        return Ok(assigned.project_id);
    };
    let located = crate::store::persistence::project_state::locate::locate_within(
        &mut **tx, machine, path, None,
    )
    .await?;
    Ok(located.map_or(assigned.project_id, |found| found.project_id))
}

impl PersistHandle {
    pub(super) async fn registered_session(
        &self,
        admitted: Admission,
        registered_project: i64,
        sighting: &Sighting,
        registration: RegistrationRow,
    ) -> Result<RegisteredWorkspaceSession, PersistError> {
        let admitted_project = admitted.project_id;
        let previous = admitted.placement_revision;
        let placed = place_admitted(self, admitted, sighting).await;
        if self.session_place_map().registration_needs_refresh(
            sighting.session_uuid,
            &placed,
            previous,
        ) {
            self.refresh_committed_place(sighting.session_uuid).await;
        }
        let project_id = if placed.project_id == admitted_project {
            registered_project
        } else {
            placed.project_id
        };
        let project_path = sqlx::query_scalar!(
            "SELECT project_path FROM projects.projects WHERE id = $1",
            project_id,
        )
        .fetch_one(self.pool())
        .await?;
        Ok(RegisteredWorkspaceSession {
            flow_admission: registration.flow_admission,
            project_id,
            project_path: (placed.resolution != "unresolved"
                && project_path != crate::store::persistence::SENTINEL_PROJECT_PATH)
                .then_some(project_path),
            project_resolution: placed.resolution,
            registered_via: registration.registered_via,
            lease_expires_at: registration.lease_expires_at,
            machine_uuid: placed.machine_uuid.unwrap_or(sighting.machine_uuid),
            location_uuid: placed.location_uuid,
            root_path: placed.root_path,
        })
    }
}

pub(super) struct RegistrationRow {
    pub(super) flow_admission: super::FlowAdmissionResult,
    pub(super) registered_via: &'static str,
    pub(super) lease_expires_at: DateTime<Utc>,
}
