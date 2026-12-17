use chrono::NaiveDate;
use sqlx::PgConnection;

use crate::store::persistence::{PersistError, PersistHandle};

pub async fn take_proposer_call(
    conn: &mut PgConnection,
    cap: i64,
) -> Result<Option<NaiveDate>, PersistError> {
    if cap <= 0 {
        return Ok(None);
    }
    Ok(sqlx::query_scalar!(
        "INSERT INTO memory.lesson_proposer_daily_budget (day, consumed)
         VALUES ((clock_timestamp() AT TIME ZONE 'UTC')::date, 1)
         ON CONFLICT (day) DO UPDATE
            SET consumed = memory.lesson_proposer_daily_budget.consumed + 1
          WHERE memory.lesson_proposer_daily_budget.consumed < $1
         RETURNING day",
        cap
    )
    .fetch_optional(conn)
    .await?)
}

impl PersistHandle {
    pub async fn return_proposer_call(&self, day: NaiveDate) -> Result<(), PersistError> {
        sqlx::query!(
            "UPDATE memory.lesson_proposer_daily_budget
                SET consumed = greatest(consumed - 1, 0) WHERE day = $1",
            day
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
