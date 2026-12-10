use uuid::Uuid;

use super::FleetRow;
use super::scope::same_root;
use crate::store::persistence::PersistError;

#[derive(Debug, thiserror::Error)]
pub enum FleetFolderError {
    #[error(
        "fleet `{slug}` has no checkout on this machine: {}. {} Run it from the machine that \
         holds its location, or define a fleet at one of its project's folders here.",
        where_it_is(*.location),
        project_here(.project.as_deref(), .local_roots)
    )]
    NotOnThisMachine {
        slug: String,
        location: Option<Uuid>,
        project: Option<String>,
        local_roots: Vec<String>,
    },
    #[error("fleet `{slug}` has no checkout here: this mike has not joined its machine")]
    NoHostMachine { slug: String },
    #[error("mike could not read where fleet `{slug}` is checked out: {source}")]
    Database {
        slug: String,
        #[source]
        source: PersistError,
    },
}

fn where_it_is(location: Option<Uuid>) -> String {
    match location {
        Some(location) => format!("its location {location} is not a live location of this machine"),
        None => "it has no location".to_string(),
    }
}

fn project_here(project: Option<&str>, roots: &[String]) -> String {
    match (project, roots) {
        (None, _) => "It has no project.".to_string(),
        (Some(project), []) => {
            format!("Its project {project} has no live location on this machine.")
        }
        (Some(project), roots) => format!(
            "Its project {project} has these live locations on this machine: {}.",
            roots.join(", ")
        ),
    }
}

struct ProjectHere {
    name: String,
    roots: Vec<String>,
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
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

    pub async fn checkout_folder(
        self,
        row: &FleetRow,
        location: Option<Uuid>,
    ) -> Result<String, FleetFolderError> {
        let Some(machine) = self.host_machine() else {
            return Err(FleetFolderError::NoHostMachine {
                slug: row.slug.clone(),
            });
        };
        let found = self.location_root_on(location, machine).await;
        match found.map_err(|source| database(row, source))? {
            Some(root) => Ok(root),
            None => Err(self.not_here(row, location, machine).await),
        }
    }

    pub async fn fleet_folder(self, row: &FleetRow) -> Result<String, FleetFolderError> {
        self.checkout_folder(row, row.location_uuid).await
    }

    pub async fn repo_folder(self, row: &FleetRow, repo: &str) -> Result<String, FleetFolderError> {
        let root = self.fleet_folder(row).await?;
        Ok(
            if same_root(repo, &root) || same_root(repo, &row.display_path) {
                root
            } else {
                repo.to_string()
            },
        )
    }

    async fn not_here(
        self,
        row: &FleetRow,
        location: Option<Uuid>,
        machine: Uuid,
    ) -> FleetFolderError {
        let project = match self.project_here(row.project_id, machine).await {
            Ok(project) => project,
            Err(source) => return database(row, source),
        };
        FleetFolderError::NotOnThisMachine {
            slug: row.slug.clone(),
            location,
            project: project.as_ref().map(|p| p.name.clone()),
            local_roots: project.map(|p| p.roots).unwrap_or_default(),
        }
    }

    async fn project_here(
        self,
        project: Option<i64>,
        machine: Uuid,
    ) -> Result<Option<ProjectHere>, PersistError> {
        let Some(project) = project else {
            return Ok(None);
        };
        Ok(sqlx::query_as!(
            ProjectHere,
            r#"WITH live AS (
                 SELECT COALESCE(p.merged_into_id, p.id) AS id
                   FROM projects.projects p WHERE p.id = $1
               ), roots AS (
                 SELECT array_agg(l.root_path ORDER BY l.root_path) AS roots
                   FROM live
                   JOIN projects.projects lp ON COALESCE(lp.merged_into_id, lp.id) = live.id
                   JOIN projects.locations l ON l.project_id = lp.id
                  WHERE l.machine_uuid = $2 AND l.gone_at IS NULL
               )
               SELECT format('%s (project %s)',
                             COALESCE(NULLIF(btrim(t.custom_name), ''), t.display_name, t.project_path),
                             t.id) AS "name!",
                      COALESCE(roots.roots, '{}') AS "roots!"
                 FROM live
                 JOIN projects.projects t ON t.id = live.id
                CROSS JOIN roots"#,
            project,
            machine,
        )
        .fetch_optional(&self.pool)
        .await?)
    }
}

fn database(row: &FleetRow, source: PersistError) -> FleetFolderError {
    FleetFolderError::Database {
        slug: row.slug.clone(),
        source,
    }
}
