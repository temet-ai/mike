use uuid::Uuid;

use super::super::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq)]
pub struct BootRow {
    pub machine_uuid: Uuid,
    pub instance_id: String,
    pub boot_generation: Uuid,
    pub build_version: String,
    pub build_sha: String,
    pub migration_version: Option<i64>,
    pub db_tier: &'static str,
    pub open_links: serde_json::Value,
    pub boot_load_ms: i32,
}

impl PersistHandle {
    pub async fn insert_boot(&self, boot: &BootRow) -> Result<i64, PersistError> {
        crate::metrics::time_db("insert_boot", async move {
            Ok(sqlx::query_scalar(
                r"INSERT INTO state.boots
                      (machine_uuid, instance_id, boot_generation, build_version, build_sha,
                       migration_version, db_tier, open_links, boot_load_ms)
                  VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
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
