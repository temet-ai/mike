use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LaterCheck {
    pub receipt: i64,
    pub command: String,
    pub exit: i32,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReportRow {
    pub note_uuid: Uuid,
    pub run_id: String,
    pub decided_at: DateTime<Utc>,
    pub variant: String,
    pub state: Value,
    pub answers: Option<Value>,
    pub later: sqlx::types::Json<Vec<LaterCheck>>,
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn judged_reports_since(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<ReportRow>, PersistError> {
        crate::metrics::time_db("learned_judged_reports", async move {
            Ok(sqlx::query_file_as!(
                ReportRow,
                "src/store/persistence/fleet/learned_sql/judged_reports_since.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn items_of_records(
        self,
        records: &[i64],
    ) -> Result<Vec<(i64, String, String)>, PersistError> {
        crate::metrics::time_db("learned_items_of_records", async move {
            Ok(
                sqlx::query_as(include_str!("learned_sql/items_of_records.sql"))
                    .bind(records)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn effects_that_arrived(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<(String, String, String, DateTime<Utc>)>, PersistError> {
        crate::metrics::time_db("learned_effects_that_arrived", async move {
            Ok(
                sqlx::query_as(include_str!("learned_sql/effects_that_arrived.sql"))
                    .bind(since)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }
}
