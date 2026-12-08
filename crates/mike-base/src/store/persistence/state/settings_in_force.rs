use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};

pub const SETTINGS_GENERATION: &str = "settings_in_force";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct InForceRows {
    pub generation: i64,
    pub shared: Vec<(String, Value)>,
    pub machine: Vec<(String, Value)>,
    pub toggles: Vec<(String, bool, bool)>,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow, serde::Serialize)]
pub struct SettingInForceRow {
    pub machine_uuid: Uuid,
    pub kind: String,
    pub key: String,
    pub value: Value,
    pub source: String,
    pub changed_at: Option<DateTime<Utc>>,
    pub changed_via: Option<String>,
    pub changed_by: Option<String>,
    pub build_sha: Option<String>,
}

const GENERATION: &str = "SELECT generation FROM memory.change_generations WHERE name = $1";

impl PersistHandle {
    pub async fn load_in_force_rows(
        &self,
        machine: Option<Uuid>,
    ) -> Result<InForceRows, PersistError> {
        crate::metrics::time_db("load_in_force_rows", async move {
            let mut tx = self.pool.begin().await?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *tx)
                .await?;
            let generation: Option<i64> = sqlx::query_scalar(GENERATION)
                .bind(SETTINGS_GENERATION)
                .fetch_optional(&mut *tx)
                .await?;
            let shared: Vec<(String, Value)> =
                sqlx::query_as("SELECT key, value FROM config.settings ORDER BY key")
                    .fetch_all(&mut *tx)
                    .await?;
            let machine_rows: Vec<(String, Value)> = match machine {
                Some(machine) => {
                    sqlx::query_as(
                        "SELECT key, value FROM config.machine_settings
                          WHERE machine_uuid = $1 ORDER BY key",
                    )
                    .bind(machine)
                    .fetch_all(&mut *tx)
                    .await?
                }
                None => Vec::new(),
            };
            let toggles: Vec<(String, bool, bool)> = sqlx::query_as(
                "SELECT key, enabled, operator_set FROM config.feature_toggles ORDER BY key",
            )
            .fetch_all(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(InForceRows {
                generation: generation.unwrap_or(0),
                shared,
                machine: machine_rows,
                toggles,
            })
        })
        .await
    }

    #[cfg(test)]
    pub(crate) async fn settings_generation(&self) -> Result<i64, PersistError> {
        crate::metrics::time_db("settings_generation", async move {
            let generation: Option<i64> = sqlx::query_scalar(GENERATION)
                .bind(SETTINGS_GENERATION)
                .fetch_optional(&self.pool)
                .await?;
            Ok(generation.unwrap_or(0))
        })
        .await
    }

    pub async fn load_settings_in_force_view(
        &self,
        machine: Uuid,
    ) -> Result<Vec<SettingInForceRow>, PersistError> {
        crate::metrics::time_db("load_settings_in_force_view", async move {
            let rows: Vec<SettingInForceRow> = sqlx::query_as(
                "SELECT machine_uuid, kind, key, value, source, changed_at, changed_via,
                        changed_by, build_sha
                   FROM state.settings_in_force
                  WHERE machine_uuid = $1
                  ORDER BY kind, key",
            )
            .bind(machine)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }
}
