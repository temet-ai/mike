use std::collections::BTreeSet;
use std::fmt;

use uuid::Uuid;

use super::{LocationState, ProjectState};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug)]
pub enum Selection {
    Unknown { near: Vec<String> },
    Ambiguous { candidates: Vec<String> },
    Db(PersistError),
}

impl From<PersistError> for Selection {
    fn from(error: PersistError) -> Self {
        Self::Db(error)
    }
}

impl From<sqlx::Error> for Selection {
    fn from(error: sqlx::Error) -> Self {
        Self::Db(PersistError::Database(error))
    }
}

impl fmt::Display for Selection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { near } if near.is_empty() => write!(f, "unknown project"),
            Self::Unknown { near } => write!(f, "unknown project, near: {}", near.join(", ")),
            Self::Ambiguous { candidates } => write!(
                f,
                "more than one project matches: {}",
                candidates.join(", ")
            ),
            Self::Db(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Selection {}

impl Selection {
    pub fn is_db(&self) -> bool {
        matches!(self, Self::Db(_))
    }
}

type Step = Vec<i64>;

impl Selection {
    pub fn into_persist(self) -> PersistError {
        match self {
            Self::Db(error) => error,
            other => PersistError::UnknownProject(other.to_string()),
        }
    }
}

impl PersistHandle {
    pub async fn project_filter(
        &self,
        selector: Option<&str>,
    ) -> Result<Option<i64>, PersistError> {
        let Some(selector) = selector.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        self.select_project_id(selector, self.host_machine())
            .await
            .map(Some)
            .map_err(Selection::into_persist)
    }

    pub async fn select_project(
        &self,
        selector: &str,
        machine: Option<Uuid>,
    ) -> Result<ProjectState, Selection> {
        let id = self.select_project_id(selector, machine).await?;
        self.project_state(id)
            .await?
            .ok_or(Selection::Unknown { near: vec![] })
    }

    pub async fn select_project_id(
        &self,
        selector: &str,
        machine: Option<Uuid>,
    ) -> Result<i64, Selection> {
        let selector = selector.trim();
        if selector.is_empty() {
            return Err(Selection::Unknown { near: vec![] });
        }
        for step in self.selection_steps(selector, machine).await? {
            let live = self.live_ids(&step).await?;
            match live.len() {
                0 => {}
                1 => return Ok(live[0]),
                _ => return Err(self.ambiguous(&live).await?),
            }
        }
        Err(Selection::Unknown {
            near: self.near_projects(selector).await?,
        })
    }

    async fn selection_steps(
        &self,
        selector: &str,
        machine: Option<Uuid>,
    ) -> Result<Vec<Step>, PersistError> {
        let mut steps = Vec::new();
        if let Ok(uuid) = Uuid::parse_str(selector) {
            steps.push(self.ids_by_uuid(uuid).await?);
        }
        if let Ok(id) = selector.parse::<i64>() {
            steps.push(vec![id]);
        }
        if let Some(machine) = machine.filter(|_| selector.starts_with('/')) {
            steps.push(self.ids_by_root(machine, selector).await?);
            steps.push(self.ids_by_former_root(machine, selector).await?);
            steps.push(self.ids_by_enclosing(machine, selector).await?);
        }
        steps.push(self.ids_by_display_key(selector).await?);
        steps.push(self.ids_by_name(selector).await?);
        steps.push(self.ids_by_former_name(selector).await?);
        steps.push(self.ids_by_last_segment(selector).await?);
        Ok(steps)
    }

    async fn ids_by_uuid(&self, uuid: Uuid) -> Result<Step, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT id FROM projects.projects WHERE project_uuid = $1",
            uuid
        )
        .fetch_all(self.pool())
        .await?)
    }

    async fn ids_by_root(&self, machine: Uuid, path: &str) -> Result<Step, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT project_id FROM projects.locations
              WHERE machine_uuid = $1 AND rtrim(root_path, '/') = rtrim($2, '/')",
            machine,
            path,
        )
        .fetch_all(self.pool())
        .await?)
    }

    async fn ids_by_former_root(&self, machine: Uuid, path: &str) -> Result<Step, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT l.project_id FROM projects.location_former_roots f
               JOIN projects.locations l ON l.location_uuid = f.location_uuid
              WHERE l.machine_uuid = $1 AND f.root_path = rtrim($2, '/')",
            machine,
            path,
        )
        .fetch_all(self.pool())
        .await?)
    }

    async fn ids_by_enclosing(&self, machine: Uuid, path: &str) -> Result<Step, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT l.project_id FROM projects.locations l
              WHERE l.location_uuid = projects.deepest_location($1, $2)",
            machine,
            path,
        )
        .fetch_all(self.pool())
        .await?)
    }

    async fn ids_by_display_key(&self, selector: &str) -> Result<Step, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT id FROM projects.projects
              WHERE project_path = $1 OR project_path = rtrim($1, '/')",
            selector,
        )
        .fetch_all(self.pool())
        .await?)
    }

    async fn ids_by_name(&self, selector: &str) -> Result<Step, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT id FROM projects.projects
              WHERE lower(COALESCE(custom_name, display_name)) = lower($1)
                 OR lower(display_name) = lower($1)",
            selector,
        )
        .fetch_all(self.pool())
        .await?)
    }

    async fn ids_by_former_name(&self, selector: &str) -> Result<Step, PersistError> {
        Ok(sqlx::query_scalar!(
            "SELECT project_id FROM projects.project_former_names WHERE lower(name) = lower($1)",
            selector,
        )
        .fetch_all(self.pool())
        .await?)
    }

    async fn ids_by_last_segment(&self, selector: &str) -> Result<Step, PersistError> {
        if selector.contains('/') {
            return Ok(vec![]);
        }
        Ok(sqlx::query_scalar!(
            r#"SELECT l.project_id FROM projects.locations l
                 JOIN projects.projects p ON p.id = l.project_id
                WHERE l.gone_at IS NULL AND NOT starts_with(p.project_path, 'machine:')
                  AND lower(substring(rtrim(l.root_path, '/') from '[^/]+$')) = lower($1)"#,
            selector,
        )
        .fetch_all(self.pool())
        .await?)
    }

    async fn live_ids(&self, ids: &[i64]) -> Result<Vec<i64>, PersistError> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let live = sqlx::query_scalar!(
            r#"SELECT DISTINCT COALESCE(merged_into_id, id) AS "id!"
                 FROM projects.projects WHERE id = ANY($1)"#,
            ids,
        )
        .fetch_all(self.pool())
        .await?;
        Ok(live
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect())
    }

    async fn ambiguous(&self, ids: &[i64]) -> Result<Selection, PersistError> {
        let candidates = sqlx::query_scalar!(
            r#"SELECT COALESCE(custom_name, display_name) || ' (' || project_uuid || ')' AS "label!"
                 FROM projects.projects WHERE id = ANY($1) ORDER BY id"#,
            ids,
        )
        .fetch_all(self.pool())
        .await?;
        Ok(Selection::Ambiguous { candidates })
    }

    async fn near_projects(&self, selector: &str) -> Result<Vec<String>, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT COALESCE(custom_name, display_name) AS "name!"
                 FROM projects.projects
                WHERE merged_into_id IS NULL
                  AND (strpos(lower(COALESCE(custom_name, display_name)), lower($1)) > 0
                       OR strpos(lower(project_path), lower($1)) > 0)
                ORDER BY last_seen DESC
                LIMIT 5"#,
            selector,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn project_state(&self, id: i64) -> Result<Option<ProjectState>, PersistError> {
        let Some(row) = sqlx::query!(
            r#"SELECT p.id, p.project_uuid, COALESCE(p.custom_name, p.display_name) AS "name!",
                      p.project_path, p.pinned,
                      EXTRACT(EPOCH FROM p.ttl_override)::bigint AS ttl_seconds
                 FROM projects.projects p
                WHERE p.id = (SELECT COALESCE(merged_into_id, id) FROM projects.projects WHERE id = $1)"#,
            id,
        )
        .fetch_optional(self.pool())
        .await?
        else {
            return Ok(None);
        };
        let locations = self.project_locations(row.id).await?;
        Ok(Some(ProjectState {
            id: row.id,
            project_uuid: row.project_uuid,
            name: row.name,
            project_path: row.project_path,
            pinned: row.pinned,
            ttl_seconds: row.ttl_seconds,
            locations,
        }))
    }

    pub async fn project_locations(&self, id: i64) -> Result<Vec<LocationState>, PersistError> {
        Ok(sqlx::query_as!(
            LocationState,
            r#"SELECT l.location_uuid, l.machine_uuid, m.name AS machine_name, l.root_path,
                      l.parent_location_uuid, l.gone_at,
                      projects.location_holds_projects(l.location_uuid) AS "holds_projects!"
                 FROM projects.locations l
                 JOIN projects.machines m ON m.machine_uuid = l.machine_uuid
                WHERE l.project_id = $1
                ORDER BY m.name, l.root_path"#,
            id,
        )
        .fetch_all(self.pool())
        .await?)
    }
}
