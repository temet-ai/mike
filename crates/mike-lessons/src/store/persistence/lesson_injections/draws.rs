use serde::Serialize;
use uuid::Uuid;

use super::super::PersistError;

const RECORD_DRAWS: &str = "INSERT INTO decisions.lesson_draws
       (attempt_id, lesson_id, session_id, lesson_revision, context_id, stage, chance, drawn)
SELECT d.attempt_id, d.lesson_id, d.session_id, d.lesson_revision, d.context_id, d.stage, d.chance,
       d.drawn
  FROM jsonb_to_recordset($1) AS d(
       attempt_id uuid, lesson_id bigint, session_id bigint, lesson_revision integer,
       context_id bigint, stage text, chance double precision, drawn boolean)
  JOIN memory.lessons l ON l.id = d.lesson_id
    ON CONFLICT (attempt_id, lesson_id) DO NOTHING";

const RECORD_STEP_DRAWS: &str = include_str!("step_draws.sql");

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DrawRow {
    pub attempt_id: Uuid,
    pub lesson_id: i64,
    pub session_id: i64,
    pub lesson_revision: Option<i32>,
    pub context_id: i64,
    pub stage: &'static str,
    pub chance: f64,
    pub drawn: bool,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn record_lesson_draws(self, rows: &[DrawRow]) -> Result<u64, PersistError> {
        let rows = serde_json::to_value(rows)?;
        crate::metrics::time_db("record_lesson_draws", async move {
            Ok(sqlx::query(RECORD_DRAWS)
                .bind(rows)
                .execute(&self.pool)
                .await?
                .rows_affected())
        })
        .await
    }

    pub async fn record_step_draws(self, rows: &[DrawRow]) -> Result<Vec<i64>, PersistError> {
        let rows = serde_json::to_value(rows)?;
        crate::metrics::time_db("record_lesson_step_draws", async move {
            Ok(sqlx::query_scalar(RECORD_STEP_DRAWS)
                .bind(rows)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }
}
