use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::session_state::FirstSight;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnEnd {
    pub at: DateTime<Utc>,
    pub outcome: Option<String>,
    pub duration_ms: Option<i64>,
}

impl PersistHandle {
    pub async fn record_turn_end(&self, session: Uuid, end: TurnEnd) -> Result<(), PersistError> {
        let session_id = self
            .admit_reported_session(session, FirstSight::default())
            .await?;
        sqlx::query(
            "INSERT INTO state.session_turn_ends AS e (session_id, ended_at, outcome, duration_ms)
             VALUES ($1, LEAST($2, now() + interval '1 minute'), $3, $4)
             ON CONFLICT (session_id) DO UPDATE
                SET ended_at = EXCLUDED.ended_at,
                    outcome = EXCLUDED.outcome,
                    duration_ms = EXCLUDED.duration_ms,
                    reported_at = now()
              WHERE e.ended_at < EXCLUDED.ended_at",
        )
        .bind(session_id)
        .bind(end.at)
        .bind(end.outcome)
        .bind(end.duration_ms.filter(|ms| *ms >= 0))
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
