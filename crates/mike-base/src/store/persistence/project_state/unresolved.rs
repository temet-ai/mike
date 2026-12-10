use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct BreakdownRow {
    pub bucket: String,
    pub reason: String,
    pub sessions: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnresolvedScopeRow {
    pub table_name: String,
    pub row_key: String,
    pub project_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnlocatedProject {
    pub project_uuid: Uuid,
    pub name: String,
    pub project_path: String,
    pub sessions: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Breakdown {
    pub rows: Vec<BreakdownRow>,
    pub unresolved_scope: Vec<UnresolvedScopeRow>,
    pub unlocated_projects: Vec<UnlocatedProject>,
}

impl Breakdown {
    pub fn count(&self, bucket: &str, reason: &str) -> i64 {
        self.rows
            .iter()
            .filter(|row| row.bucket == bucket && row.reason == reason)
            .map(|row| row.sessions)
            .sum()
    }
}

impl PersistHandle {
    pub async fn session_breakdown(
        &self,
        machine: Option<Uuid>,
        since: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<Vec<BreakdownRow>, PersistError> {
        Ok(sqlx::query_as::<_, BreakdownRow>(
            "SELECT bucket, reason, sessions FROM projects.unresolved_breakdown($1, $2, $3)",
        )
        .bind(machine)
        .bind(since)
        .bind(until)
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn breakdown(
        &self,
        machine: Option<Uuid>,
        since: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<Breakdown, PersistError> {
        Ok(Breakdown {
            rows: self.session_breakdown(machine, since, until).await?,
            unresolved_scope: self.unresolved_scope_rows().await?,
            unlocated_projects: self.unlocated_projects().await?,
        })
    }

    pub async fn unresolved_scope_rows(&self) -> Result<Vec<UnresolvedScopeRow>, PersistError> {
        Ok(sqlx::query_as!(
            UnresolvedScopeRow,
            r#"SELECT x.table_name AS "table_name!", x.row_key AS "row_key!",
                      COALESCE(x.row->>'project_path', '') AS "project_path!"
                 FROM projects.retired_scoped_rows x
               UNION
               SELECT 'launch.fleets', f.fleet_uuid::text, ''
                 FROM launch.fleets f
                WHERE f.project_id IS NULL
                  AND NOT EXISTS (SELECT 1 FROM projects.retired_scoped_rows x
                                   WHERE x.table_name = 'launch.fleets' AND x.row_key = f.fleet_uuid::text)
               UNION
               SELECT 'launch.runs', r.run_id, ''
                 FROM launch.runs r
                WHERE r.project_id IS NULL
                  AND NOT EXISTS (SELECT 1 FROM projects.retired_scoped_rows x
                                   WHERE x.table_name = 'launch.runs' AND x.row_key = r.run_id)
               ORDER BY 1, 2"#,
        )
        .fetch_all(self.pool())
        .await?)
    }

    pub async fn unlocated_projects(&self) -> Result<Vec<UnlocatedProject>, PersistError> {
        Ok(sqlx::query_as!(
            UnlocatedProject,
            r#"SELECT p.project_uuid, COALESCE(p.custom_name, p.display_name) AS "name!",
                      p.project_path,
                      (SELECT count(*) FROM sessions.sessions s WHERE s.project_id = p.id) AS "sessions!"
                 FROM projects.projects p
                WHERE p.merged_into_id IS NULL
                  AND p.project_path <> '(no project)'
                  AND NOT starts_with(p.project_path, 'machine:')
                  AND NOT EXISTS (SELECT 1 FROM projects.locations l WHERE l.project_id = p.id)
                ORDER BY p.last_seen DESC"#,
        )
        .fetch_all(self.pool())
        .await?)
    }
}
