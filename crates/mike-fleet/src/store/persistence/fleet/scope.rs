use uuid::Uuid;

use super::FleetRow;
use crate::store::persistence::PersistError;
use crate::store::persistence::project_state::Selection;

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
}

pub fn same_root(root: &str, path: &str) -> bool {
    root.trim_end_matches('/') == path.trim_end_matches('/')
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn scope_of_path(self, path: &str) -> Result<FleetScope, PersistError> {
        let host = self.host_machine();
        if let Some(machine) = host
            && let Some(located) = self.locate_path(machine, path).await?
        {
            return Ok(FleetScope {
                project_id: Some(located.project_id),
                location_uuid: same_root(&located.root_path, path)
                    .then_some(located.location_uuid),
            });
        }
        match self.select_project_id(path, host).await {
            Ok(id) => Ok(FleetScope {
                project_id: Some(id),
                location_uuid: None,
            }),
            Err(Selection::Db(error)) => Err(error),
            Err(_) => Ok(FleetScope::default()),
        }
    }

    pub async fn location_root_on(
        self,
        location: Option<Uuid>,
        machine: Uuid,
    ) -> Result<Option<String>, PersistError> {
        let Some(location) = location else {
            return Ok(None);
        };
        Ok(sqlx::query_scalar!(
            "SELECT root_path FROM projects.locations
              WHERE location_uuid = $1 AND machine_uuid = $2 AND gone_at IS NULL",
            location,
            machine,
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    async fn resolve_checkout(
        self,
        location: Option<Uuid>,
        stored: &str,
    ) -> Result<Option<String>, PersistError> {
        let Some(host) = self.host_machine() else {
            return Ok(None);
        };
        if let Some(root) = self.location_root_on(location, host).await? {
            return Ok(Some(root));
        }
        Ok(self
            .locate_path(host, stored)
            .await?
            .filter(|located| same_root(&located.root_path, stored))
            .map(|located| located.root_path))
    }

    pub async fn checkout_folder(self, location: Option<Uuid>, stored: &str) -> String {
        match self.resolve_checkout(location, stored).await {
            Ok(Some(folder)) => folder,
            Ok(None) => stored.to_string(),
            Err(error) => {
                tracing::warn!(path = %stored, error = %error, "mike could not read the fleet's checkout location; using its stored path");
                stored.to_string()
            }
        }
    }

    pub async fn fleet_folder(self, row: &FleetRow) -> String {
        self.checkout_folder(row.location_uuid, &row.project_path)
            .await
    }

    pub async fn repo_folder(self, row: &FleetRow, repo: &str) -> String {
        let location = row
            .location_uuid
            .filter(|_| same_root(repo, &row.project_path));
        self.checkout_folder(location, repo).await
    }

    pub async fn run_scope(
        self,
        fleet: &FleetRow,
        path: &str,
    ) -> Result<FleetScope, PersistError> {
        if same_root(&fleet.project_path, path) {
            return Ok(FleetScope::of(fleet));
        }
        let scope = self.scope_of_path(path).await?;
        Ok(FleetScope {
            project_id: scope.project_id.or(fleet.project_id),
            location_uuid: scope.location_uuid,
        })
    }
}
