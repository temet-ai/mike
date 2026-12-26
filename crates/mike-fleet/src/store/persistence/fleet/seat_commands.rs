use chrono::{DateTime, Utc};

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeatCommand {
    pub task_id: String,
    pub command: String,
    pub launched_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastStep {
    pub at: DateTime<Utc>,
    pub calls_a_tool: bool,
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn seat_commands(self, session_db_id: i64) -> Result<Vec<SeatCommand>, PersistError> {
        crate::metrics::time_db("fleet_seat_commands", async move {
            Ok(sqlx::query_file_as!(
                SeatCommand,
                "src/store/persistence/fleet/seat_commands_sql/commands.sql",
                session_db_id,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn seat_last_step(
        self,
        session_db_id: i64,
    ) -> Result<Option<LastStep>, PersistError> {
        crate::metrics::time_db("fleet_seat_last_step", async move {
            Ok(sqlx::query_file_as!(
                LastStep,
                "src/store/persistence/fleet/seat_commands_sql/last_step.sql",
                session_db_id,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }
}
