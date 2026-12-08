use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct FreezeRow {
    pub session_uuid: Uuid,
    pub machine_uuid: Uuid,
    pub boot_id: Option<i64>,
    pub version: Option<i64>,
    pub toggles: serde_json::Value,
    pub frozen_at: DateTime<Utc>,
}

const SELECT_FREEZE: &str =
    "SELECT session_uuid, machine_uuid, boot_id, version, toggles, frozen_at
   FROM state.session_toggle_freezes
  WHERE session_uuid = $1";

const SELECT_MACHINE_FREEZES: &str =
    "SELECT session_uuid, machine_uuid, boot_id, version, toggles, frozen_at
   FROM state.session_toggle_freezes
  WHERE machine_uuid = $1 AND frozen_at >= $2";

const SWEEP_FREEZES: &str = "DELETE FROM state.session_toggle_freezes
  WHERE session_uuid IN (SELECT session_uuid FROM state.session_toggle_freezes
                          WHERE frozen_at < $1
                          LIMIT $2)";

impl PersistHandle {
    pub async fn insert_toggle_freeze(&self, row: &FreezeRow) -> Result<bool, PersistError> {
        crate::metrics::time_db("insert_toggle_freeze", async move {
            let inserted: Option<Uuid> = sqlx::query_scalar(
                "INSERT INTO state.session_toggle_freezes
                     (session_uuid, machine_uuid, boot_id, version, toggles, frozen_at)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (session_uuid) DO NOTHING
                 RETURNING session_uuid",
            )
            .bind(row.session_uuid)
            .bind(row.machine_uuid)
            .bind(row.boot_id)
            .bind(row.version)
            .bind(&row.toggles)
            .bind(row.frozen_at)
            .fetch_optional(&self.pool)
            .await?;
            Ok(inserted.is_some())
        })
        .await
    }

    pub async fn load_toggle_freeze(
        &self,
        session: Uuid,
    ) -> Result<Option<FreezeRow>, PersistError> {
        crate::metrics::time_db("load_toggle_freeze", async move {
            let row: Option<FreezeRow> = sqlx::query_as(SELECT_FREEZE)
                .bind(session)
                .fetch_optional(&self.pool)
                .await?;
            Ok(row)
        })
        .await
    }

    pub async fn load_toggle_freezes(
        &self,
        machine: Uuid,
        since: DateTime<Utc>,
    ) -> Result<Vec<FreezeRow>, PersistError> {
        crate::metrics::time_db("load_toggle_freezes", async move {
            let rows: Vec<FreezeRow> = sqlx::query_as(SELECT_MACHINE_FREEZES)
                .bind(machine)
                .bind(since)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn sweep_toggle_freezes(
        &self,
        older_than: DateTime<Utc>,
        batch: i64,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("sweep_toggle_freezes", async move {
            Ok(sqlx::query(SWEEP_FREEZES)
                .bind(older_than)
                .bind(batch.max(1))
                .execute(&self.pool)
                .await?
                .rows_affected())
        })
        .await
    }
}
