use chrono::{DateTime, Utc};

use super::effect::ACTION_EFFECT_SQL_VERSION;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct LessonActionRow {
    pub lesson_id: i64,
    pub text: String,
    pub stage: String,
    pub source: String,
    pub created_at: DateTime<Utc>,
    pub project_path: Option<String>,
    pub k_before: Option<i32>,
    pub n_before: Option<i32>,
    pub window_start_before: Option<DateTime<Utc>>,
    pub window_end_before: Option<DateTime<Utc>>,
    pub k_after: Option<i32>,
    pub n_after: Option<i32>,
    pub window_start_after: Option<DateTime<Utc>>,
    pub window_end_after: Option<DateTime<Utc>>,
}

impl crate::store::persistence::eval_repo::EvalDb<'_> {
    pub async fn list_lesson_actions(
        self,
        project_id: Option<i64>,
    ) -> Result<Vec<LessonActionRow>, PersistError> {
        crate::metrics::time_db("list_lesson_actions", async move {
            let rows = match project_id {
                Some(project_id) => {
                    sqlx::query_file_as!(
                        LessonActionRow,
                        "src/store/persistence/improvement/lesson_actions_for_project.sql",
                        project_id,
                        ACTION_EFFECT_SQL_VERSION,
                    )
                    .fetch_all(&self.pool)
                    .await?
                }
                None => {
                    sqlx::query_file_as!(
                        LessonActionRow,
                        "src/store/persistence/improvement/lesson_actions.sql",
                        ACTION_EFFECT_SQL_VERSION,
                    )
                    .fetch_all(&self.pool)
                    .await?
                }
            };
            Ok(rows)
        })
        .await
    }

    pub async fn get_lesson_action(
        self,
        lesson_id: i64,
    ) -> Result<Option<LessonActionRow>, PersistError> {
        crate::metrics::time_db("get_lesson_action", async move {
            let row = sqlx::query_file_as!(
                LessonActionRow,
                "src/store/persistence/improvement/lesson_action_by_id.sql",
                lesson_id,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(row)
        })
        .await
    }
}
