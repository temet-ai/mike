use std::sync::Arc;

use arc_swap::ArcSwap;
use uuid::Uuid;

use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedLocation {
    pub location_uuid: Uuid,
    pub project_id: i64,
    pub root: String,
    pub machine_home: bool,
    pub repository: bool,
    pub holds_projects: bool,
}

#[derive(Default)]
pub struct LocationIndex {
    locations: ArcSwap<Vec<IndexedLocation>>,
}

impl LocationIndex {
    pub fn replace(&self, locations: Vec<IndexedLocation>) {
        self.locations.store(Arc::new(locations));
    }

    pub fn len(&self) -> usize {
        self.locations.load().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn root_for(&self, place: super::super::session_tree::RequestPlace) -> Option<String> {
        let location = place.location_uuid?;
        self.locations
            .load()
            .iter()
            .find(|entry| entry.location_uuid == location && entry.project_id == place.project_id)
            .map(|entry| entry.root.clone())
    }

    pub fn locate(&self, path: &str, floor: Option<&str>) -> Option<IndexedLocation> {
        deepest(&self.locations.load(), path, floor).cloned()
    }
}

pub fn deepest<'a>(
    locations: &'a [IndexedLocation],
    path: &str,
    floor: Option<&str>,
) -> Option<&'a IndexedLocation> {
    let path = path.trim_end_matches('/');
    let floor_len = floor.map(|floor| floor.trim_end_matches('/').len());
    locations
        .iter()
        .filter(|location| holds(location, path))
        .filter(|location| floor_len.is_none_or(|len| location.root.len() >= len))
        .min_by(|a, b| {
            b.root
                .len()
                .cmp(&a.root.len())
                .then(a.location_uuid.cmp(&b.location_uuid))
        })
}

fn holds(location: &IndexedLocation, path: &str) -> bool {
    if location.root == path {
        return true;
    }
    let below = path
        .strip_prefix(location.root.as_str())
        .is_some_and(|rest| rest.starts_with('/'));
    below && !location.machine_home && (location.repository || !location.holds_projects)
}

impl PersistHandle {
    pub fn location_index(&self) -> Arc<LocationIndex> {
        self.memo::<LocationIndex>()
    }

    pub async fn reload_location_index(&self) -> Result<usize, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(0);
        };
        let locations = indexed_locations(self, machine).await?;
        let count = locations.len();
        self.location_index().replace(locations);
        Ok(count)
    }
}

pub async fn indexed_locations(
    persist: &PersistHandle,
    machine: Uuid,
) -> Result<Vec<IndexedLocation>, PersistError> {
    Ok(sqlx::query_as!(
        IndexedLocation,
        r#"SELECT l.location_uuid, COALESCE(p.merged_into_id, p.id) AS "project_id!",
                  rtrim(l.root_path, '/') AS "root!",
                  starts_with(p.project_path, 'machine:') AS "machine_home!",
                  l.origin_url IS NOT NULL AS "repository!",
                  projects.location_holds_projects(l.location_uuid) AS "holds_projects!"
             FROM projects.locations l
             JOIN projects.projects p ON p.id = l.project_id
            WHERE l.machine_uuid = $1 AND l.gone_at IS NULL"#,
        machine,
    )
    .fetch_all(persist.pool())
    .await?)
}
