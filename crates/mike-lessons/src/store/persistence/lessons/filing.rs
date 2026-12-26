use chrono::{DateTime, Utc};
use serde::Serialize;

use super::changes::Cause;
use crate::store::persistence::PersistError;

pub const BY_HAND: &str = "operator";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct LessonChange {
    pub id: i64,
    pub field: String,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub lesson_revision: i32,
    pub cause: Option<String>,
    pub attempt_id: Option<uuid::Uuid>,
    pub changed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct LessonFiledAs {
    pub topic: Option<String>,
    pub audience: Option<String>,
    pub audience_role: Option<String>,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn lesson_filed_as(
        self,
        lesson_id: i64,
    ) -> Result<Option<LessonFiledAs>, PersistError> {
        crate::metrics::time_db("lesson_filed_as", async move {
            Ok(sqlx::query_as(
                "SELECT topic, audience, audience_role FROM memory.lessons WHERE id = $1",
            )
            .bind(lesson_id)
            .fetch_optional(self.pool())
            .await?)
        })
        .await
    }

    pub async fn file_lesson_by_hand(
        self,
        lesson_id: i64,
        topic: Option<&str>,
        audience: Option<&str>,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("file_lesson_by_hand", async move {
            let mut tx = self.pool().begin().await?;
            Cause::of(BY_HAND, None).say(&mut tx).await?;
            let done = sqlx::query(
                "UPDATE memory.lessons
                    SET topic = COALESCE($2, topic), audience = COALESCE($3, audience)
                  WHERE id = $1 AND archived_at IS NULL
                    AND ($3::text IS NULL OR audience_role IS NULL)",
            )
            .bind(lesson_id)
            .bind(topic)
            .bind(audience)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            tx.commit().await?;
            Ok(done > 0)
        })
        .await
    }

    pub async fn lesson_changes(self, lesson_id: i64) -> Result<Vec<LessonChange>, PersistError> {
        crate::metrics::time_db("lesson_changes", async move {
            Ok(sqlx::query_as(
                "SELECT id, field, old_value, new_value, lesson_revision, cause, attempt_id,
                        changed_at
                   FROM memory.lesson_changes WHERE lesson_id = $1 ORDER BY id DESC",
            )
            .bind(lesson_id)
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }
}
