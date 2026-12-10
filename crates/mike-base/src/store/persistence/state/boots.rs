use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq)]
pub struct BootRow {
    pub machine_uuid: Uuid,
    pub instance_id: String,
    pub boot_generation: Uuid,
    pub build_version: String,
    pub build_sha: String,
    pub build_committed_at: Option<DateTime<Utc>>,
    pub migration_version: Option<i64>,
    pub db_tier: &'static str,
    pub open_links: serde_json::Value,
    pub boot_load_ms: i32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BootLive {
    pub known_roles: Option<Vec<String>>,
    pub expected_workers: Option<Vec<String>>,
    pub settings_version: Option<i64>,
    pub settings_loaded_at: Option<DateTime<Utc>>,
    pub restart_pending: Option<Vec<String>>,
    pub listener: Option<String>,
    pub listener_since: Option<DateTime<Utc>>,
    pub last_notice_at: Option<DateTime<Utc>>,
    pub feed: Option<String>,
    pub feed_since: Option<DateTime<Utc>>,
}

const UPDATE_BOOT_LIVE: &str = r"UPDATE state.boots SET
        known_roles = COALESCE($2, known_roles),
        expected_workers = COALESCE($3, expected_workers),
        settings_version = COALESCE($4, settings_version),
        settings_loaded_at = COALESCE($5, settings_loaded_at),
        restart_pending = COALESCE($6, restart_pending),
        listener = COALESCE($7, listener),
        listener_since = COALESCE($8, listener_since),
        last_notice_at = COALESCE($9, last_notice_at),
        feed = COALESCE($10, feed),
        feed_since = COALESCE($11, feed_since)
    WHERE id = $1";

impl PersistHandle {
    pub async fn update_boot_live(
        &self,
        boot_id: i64,
        live: &BootLive,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("update_boot_live", async move {
            sqlx::query(UPDATE_BOOT_LIVE)
                .bind(boot_id)
                .bind(&live.known_roles)
                .bind(&live.expected_workers)
                .bind(live.settings_version)
                .bind(live.settings_loaded_at)
                .bind(&live.restart_pending)
                .bind(&live.listener)
                .bind(live.listener_since)
                .bind(live.last_notice_at)
                .bind(&live.feed)
                .bind(live.feed_since)
                .execute(&self.pool)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn insert_boot(&self, boot: &BootRow) -> Result<i64, PersistError> {
        crate::metrics::time_db("insert_boot", async move {
            Ok(sqlx::query_scalar(
                r"INSERT INTO state.boots
                      (machine_uuid, instance_id, boot_generation, build_version, build_sha,
                       migration_version, db_tier, open_links, boot_load_ms, build_committed_at)
                  VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                  RETURNING id",
            )
            .bind(boot.machine_uuid)
            .bind(&boot.instance_id)
            .bind(boot.boot_generation)
            .bind(&boot.build_version)
            .bind(&boot.build_sha)
            .bind(boot.migration_version)
            .bind(boot.db_tier)
            .bind(&boot.open_links)
            .bind(boot.boot_load_ms)
            .bind(boot.build_committed_at)
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn record_boot_stop(&self, boot_id: i64, unsaved: usize) -> Result<(), PersistError> {
        let unsaved = i32::try_from(unsaved).unwrap_or(i32::MAX);
        crate::metrics::time_db("record_boot_stop", async move {
            sqlx::query(
                "UPDATE state.boots SET stopped_at = now(), unsaved_at_stop = $2 WHERE id = $1",
            )
            .bind(boot_id)
            .bind(unsaved)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }
}
