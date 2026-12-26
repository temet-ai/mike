use super::changes::Cause;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LessonForAudience {
    pub id: i64,
    pub revision: i32,
    pub project_id: Option<i64>,
    pub kind: String,
    pub text: String,
    pub topic: Option<String>,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn lessons_without_audience(
        self,
        limit: i64,
        waiting: &[i64],
    ) -> Result<Vec<LessonForAudience>, PersistError> {
        crate::metrics::time_db("lessons_without_audience", async move {
            Ok(sqlx::query_as(
                "SELECT l.id, l.revision, l.project_id, k.code AS kind, l.text, l.topic
                     FROM memory.lessons l
                     JOIN memory.lesson_kinds k ON k.id = l.kind_id
                    WHERE l.audience IS NULL
                      AND l.archived_at IS NULL
                      AND l.id <> ALL($2)
                    ORDER BY (l.retired_at IS NULL) DESC, random()
                    LIMIT $1",
            )
            .bind(limit)
            .bind(waiting)
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn set_lesson_audience(
        self,
        lesson_id: i64,
        audience: &str,
        cause: &Cause<'_>,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("set_lesson_audience", async move {
            let mut tx = self.pool.begin().await?;
            cause.say(&mut tx).await?;
            let result = sqlx::query!(
                "UPDATE memory.lessons
                    SET audience = $2
                  WHERE id = $1
                    AND audience IS NULL",
                lesson_id,
                audience
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(result.rows_affected() > 0)
        })
        .await
    }

    pub async fn fleet_rules_of_session(
        self,
        session: uuid::Uuid,
    ) -> Result<Option<Vec<String>>, PersistError> {
        crate::metrics::time_db("fleet_rules_of_session", async move {
            let rules = sqlx::query_scalar!(
                r#"SELECT f.definition -> 'rules' AS "rules?"
                     FROM launch.launches l
                     JOIN launch.fleets f ON f.run_id = l.run_id
                    WHERE l.session_uuid = $1
                    ORDER BY l.created_at DESC, l.id DESC, f.id DESC
                    LIMIT 1"#,
                session
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(rules.map(|rules| {
                rules
                    .as_ref()
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|rule| rule.as_str().map(str::to_owned))
                    .collect()
            }))
        })
        .await
    }
}
