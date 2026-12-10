use std::path::Path;

use uuid::Uuid;

use super::FleetRow;
use crate::store::persistence::PersistError;
use crate::store::persistence::launch::RunScope;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::project_state::write::AddedLocation;
use crate::workspace::checkouts::project_or_new;
use crate::workspace::git_repo::{RepoIdentity, repo_identity_bounded};

pub use crate::store::persistence::launch::run_scope::same_root;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FleetScope {
    pub project_id: Option<i64>,
    pub location_uuid: Option<Uuid>,
}

impl FleetScope {
    pub fn of(row: &FleetRow) -> Self {
        Self {
            project_id: row.project_id,
            location_uuid: row.location_uuid,
        }
    }

    fn located(project_id: i64, location_uuid: Uuid) -> Self {
        Self {
            project_id: Some(project_id),
            location_uuid: Some(location_uuid),
        }
    }
}

impl From<RunScope> for FleetScope {
    fn from(scope: RunScope) -> Self {
        Self {
            project_id: scope.project_id,
            location_uuid: scope.location_uuid,
        }
    }
}

impl From<FleetScope> for RunScope {
    fn from(scope: FleetScope) -> Self {
        Self {
            project_id: scope.project_id,
            location_uuid: scope.location_uuid,
        }
    }
}

fn refused(folder: &str, why: &str) -> PersistError {
    PersistError::UnknownProject(format!(
        "mike will not define a fleet at {folder}: {why}. Define it at the root of a project's \
         location on this machine (list_project_locations names them) or at the root of a git \
         checkout."
    ))
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn scope_of_path(self, folder: &str) -> Result<FleetScope, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Err(refused(folder, "this mike has not joined its machine"));
        };
        if let Some(located) = self
            .locate_path(machine, folder)
            .await?
            .filter(|located| same_root(&located.root_path, folder))
        {
            return Ok(FleetScope::located(
                located.project_id,
                located.location_uuid,
            ));
        }
        let identity = repo_identity_bounded(Path::new(folder))
            .await
            .filter(|identity| same_root(&identity.checkout_root.to_string_lossy(), folder));
        let Some(identity) = identity else {
            return Err(refused(
                folder,
                "it is no project's location on this machine and not the root of a git checkout",
            ));
        };
        self.add_checkout_location(machine, folder, &identity).await
    }

    async fn add_checkout_location(
        self,
        machine: Uuid,
        folder: &str,
        identity: &RepoIdentity,
    ) -> Result<FleetScope, PersistError> {
        let Some(project) = project_or_new(&self, machine, identity).await? else {
            return Err(refused(
                folder,
                "it is a git checkout, but no project holds its main checkout or its origin, and \
                 it has no origin to make a project from",
            ));
        };
        let root = identity.checkout_root.to_string_lossy();
        let location = match self.add_location(project, machine, &root).await? {
            AddedLocation::Added(location) | AddedLocation::Existing(location) => location,
            AddedLocation::TransientRefused => {
                return Err(refused(
                    folder,
                    "it is a temporary folder, never a location",
                ));
            }
            AddedLocation::HeldByOtherProject => {
                return Err(refused(
                    folder,
                    "another project holds a location at this folder",
                ));
            }
        };
        if let Some(origin) = identity.origin_url.as_deref() {
            self.set_location_origin(location, origin).await?;
        }
        let project = self
            .locate_path(machine, &root)
            .await?
            .map_or(project, |located| located.project_id);
        Ok(FleetScope::located(project, location))
    }

    pub async fn run_scope(self, fleet: &FleetRow, path: &str) -> Result<FleetScope, PersistError> {
        if fleet.location_uuid.is_some() && same_root(&fleet.display_path, path) {
            return Ok(FleetScope::of(fleet));
        }
        let scope = self.launch().run_scope_at(Some(path)).await?;
        Ok(FleetScope {
            project_id: scope.project_id.or(fleet.project_id),
            location_uuid: scope.location_uuid,
        })
    }
}
