use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct MikeNowRow {
    pub machine_uuid: Uuid,
    pub name: Option<String>,
    pub up: bool,
    pub up_basis: String,
    pub boot_id: i64,
    pub boot_generation: Uuid,
    pub build_version: Option<String>,
    pub build_sha: Option<String>,
    pub started_at: DateTime<Utc>,
    pub stopped_at: Option<DateTime<Utc>>,
    pub heartbeat_at: Option<DateTime<Utc>>,
    pub db_tier: String,
    pub binary_migration_max: Option<i64>,
    pub ledger_max: Option<i64>,
    pub ledger_ahead: Option<bool>,
    pub settings_version: Option<i64>,
    pub settings_loaded_at: Option<DateTime<Utc>>,
    pub generation_now: Option<i64>,
    pub settings_behind: Option<bool>,
    pub restart_pending: Option<Vec<String>>,
    pub listener: Option<String>,
    pub listener_since: Option<DateTime<Utc>>,
    pub last_notice_at: Option<DateTime<Utc>>,
    pub feed: Option<String>,
    pub feed_since: Option<DateTime<Utc>>,
    pub known_roles: Option<Vec<String>>,
    pub expected_workers: Option<Vec<String>>,
    pub role_counts: Value,
    pub links: Value,
    pub dependencies: Value,
    pub limiter_windows: Value,
    pub spend_today: Value,
    pub spend_today_usd: f64,
    pub spend_ceiling_usd: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct WorkerRoleRow {
    pub role: String,
    pub holder_machine: Option<Uuid>,
    pub heartbeat_at: Option<DateTime<Utc>>,
    pub heartbeat_age_secs: Option<f64>,
    pub lease_fresh: bool,
    pub status: String,
    pub worker: Option<String>,
    pub last_skip: Option<String>,
    pub quiet_until: Option<DateTime<Utc>>,
    pub skip_detail: Option<String>,
    pub last_result: Option<Value>,
    pub last_useful_at: Option<DateTime<Utc>>,
}

impl WorkerRoleRow {
    pub fn status_in_words(&self) -> String {
        let status = self.status.replace('_', " ");
        match &self.skip_detail {
            Some(detail) => format!("{status} ({})", detail.replace("; ", ", ")),
            None => status,
        }
    }
}

const READ_MIKE_NOW: &str = include_str!("mike_now.sql");

impl PersistHandle {
    pub async fn read_mike_now(
        &self,
        machine: Option<Uuid>,
    ) -> Result<Vec<MikeNowRow>, PersistError> {
        crate::metrics::time_db("read_mike_now", async move {
            let rows: Vec<MikeNowRow> = sqlx::query_as(READ_MIKE_NOW)
                .bind(machine)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn read_worker_roles(&self) -> Result<Vec<WorkerRoleRow>, PersistError> {
        crate::metrics::time_db("read_worker_roles", async move {
            let rows: Vec<WorkerRoleRow> = sqlx::query_as(
                "SELECT role, holder_machine, heartbeat_at, heartbeat_age_secs, lease_fresh, status,
                        worker, last_skip, quiet_until, skip_detail, last_result, last_useful_at
                   FROM state.worker_roles
                  ORDER BY role",
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }
}
