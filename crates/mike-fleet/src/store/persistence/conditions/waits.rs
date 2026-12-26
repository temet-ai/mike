use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use super::types::ConditionError;
use crate::store::persistence::fleet_repo::FleetDb;

#[derive(Debug, Clone, PartialEq)]
pub struct WaitRow {
    pub session_uuid: Uuid,
    pub condition_uuid: Uuid,
    pub state: String,
    pub kind: String,
    pub spec: Value,
    pub not_before: DateTime<Utc>,
    pub deadline: Option<DateTime<Utc>>,
    pub last_verdict: Option<String>,
    pub last_verdict_reason: Option<String>,
    pub last_verdict_at: Option<DateTime<Utc>>,
}

impl FleetDb<'_> {
    pub async fn waits_of_sessions(
        self,
        sessions: &[Uuid],
    ) -> Result<Vec<WaitRow>, ConditionError> {
        if sessions.is_empty() {
            return Ok(Vec::new());
        }
        let rows = sqlx::query_file_as!(
            WaitRow,
            "src/store/persistence/conditions/sql/seat_waits.sql",
            sessions
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }
}
