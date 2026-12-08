use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct DependencyRow {
    pub dependency: String,
    pub scope: String,
    pub condition: String,
    pub since: DateTime<Utc>,
    pub detail: serde_json::Value,
    pub affects_sessions: bool,
    pub checked_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct MachineDependencyRow {
    machine_uuid: Uuid,
    #[sqlx(flatten)]
    row: DependencyRow,
}

const UPSERT_DEPENDENCY: &str = r"INSERT INTO state.dependencies AS d
        (machine_uuid, dependency, scope, condition, since, detail, affects_sessions, checked_at)
    VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
    ON CONFLICT (machine_uuid, dependency, scope) DO UPDATE SET
        since = CASE WHEN d.condition = EXCLUDED.condition THEN d.since ELSE EXCLUDED.since END,
        condition = EXCLUDED.condition,
        detail = EXCLUDED.detail,
        affects_sessions = EXCLUDED.affects_sessions,
        checked_at = GREATEST(d.checked_at, EXCLUDED.checked_at)";

impl PersistHandle {
    pub async fn upsert_dependency(
        &self,
        machine: Uuid,
        row: &DependencyRow,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("upsert_dependency", async move {
            sqlx::query(UPSERT_DEPENDENCY)
                .bind(machine)
                .bind(&row.dependency)
                .bind(&row.scope)
                .bind(&row.condition)
                .bind(row.since)
                .bind(&row.detail)
                .bind(row.affects_sessions)
                .bind(row.checked_at)
                .execute(&self.pool)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn load_dependencies(
        &self,
        dependency: &str,
    ) -> Result<Vec<(Uuid, DependencyRow)>, PersistError> {
        crate::metrics::time_db("load_dependencies", async move {
            let rows: Vec<MachineDependencyRow> = sqlx::query_as(
                "SELECT machine_uuid, dependency, scope, condition, since, detail,
                        affects_sessions, checked_at
                   FROM state.dependencies
                  WHERE dependency = $1
                  ORDER BY machine_uuid, scope",
            )
            .bind(dependency)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().map(|r| (r.machine_uuid, r.row)).collect())
        })
        .await
    }
}
