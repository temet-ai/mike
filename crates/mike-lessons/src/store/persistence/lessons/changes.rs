use sqlx::PgConnection;
use uuid::Uuid;

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cause<'a> {
    pub cause: &'a str,
    pub attempt_id: Option<Uuid>,
    pub batch: Option<Uuid>,
}

impl<'a> Cause<'a> {
    pub fn of(cause: &'a str, attempt_id: Option<Uuid>) -> Self {
        Self {
            cause,
            attempt_id,
            batch: None,
        }
    }

    pub fn in_batch(mut self, batch: Uuid) -> Self {
        self.batch = Some(batch);
        self
    }

    pub async fn say(&self, conn: &mut PgConnection) -> Result<(), PersistError> {
        let said = serde_json::json!({
            "cause": self.cause, "attempt_id": self.attempt_id, "batch": self.batch,
        });
        sqlx::query("SELECT set_config('mike.lesson_change', $1, true)")
            .bind(said.to_string())
            .execute(conn)
            .await?;
        Ok(())
    }
}
