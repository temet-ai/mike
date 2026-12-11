use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LessonForAudience {
    pub id: i64,
    pub project_id: Option<i64>,
    pub kind: String,
    pub text: String,
    pub topic: Option<String>,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn lessons_without_audience(
        self,
        limit: i64,
    ) -> Result<Vec<LessonForAudience>, PersistError> {
        crate::metrics::time_db("lessons_without_audience", async move {
            Ok(sqlx::query_as!(
                LessonForAudience,
                r#"SELECT l.id, l.project_id, k.code AS "kind!", l.text, l.topic
                     FROM memory.lessons l
                     JOIN memory.lesson_kinds k ON k.id = l.kind_id
                    WHERE l.audience IS NULL
                      AND l.archived_at IS NULL
                    ORDER BY (l.retired_at IS NULL) DESC, l.id
                    LIMIT $1"#,
                limit
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn set_lesson_audience(
        self,
        lesson_id: i64,
        audience: &str,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("set_lesson_audience", async move {
            let result = sqlx::query!(
                "UPDATE memory.lessons
                    SET audience = $2
                  WHERE id = $1
                    AND audience IS NULL",
                lesson_id,
                audience
            )
            .execute(&self.pool)
            .await?;
            Ok(result.rows_affected() > 0)
        })
        .await
    }
}
