use uuid::Uuid;

use crate::store::persistence::PersistError;

pub use crate::lesson_cache::LessonSituation;

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn refresh_lesson_situations(
        self,
        model: &str,
        embedder_key: &str,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("refresh_lesson_situations", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/lessons/refresh_situations.sql",
                model,
                embedder_key
            )
            .execute(self.pool())
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn lesson_situations(
        self,
        model: &str,
    ) -> Result<Vec<LessonSituation>, PersistError> {
        crate::metrics::time_db("lesson_situations", async move {
            Ok(sqlx::query_as!(
                LessonSituation,
                r#"SELECT s.lesson_id, s.used_mean::real[] AS "used_mean: Vec<f32>", s.used_n,
                          s.not_used_mean::real[] AS "not_used_mean: Vec<f32>", s.not_used_n
                     FROM memory.lesson_situations s
                     JOIN memory.lessons l ON l.id = s.lesson_id
                    WHERE s.embedding_model = $1
                      AND l.retired_at IS NULL AND l.archived_at IS NULL"#,
                model
            )
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }

    pub async fn recent_turn_vectors(
        self,
        session: Uuid,
        embedder_key: &str,
        limit: i64,
    ) -> Result<Vec<Vec<f32>>, PersistError> {
        crate::metrics::time_db("recent_turn_vectors", async move {
            let rows = sqlx::query_file!(
                "src/store/persistence/lessons/recent_turn_vectors.sql",
                session,
                embedder_key,
                limit
            )
            .fetch_all(self.pool())
            .await?;
            Ok(rows.into_iter().map(|row| row.embedding).collect())
        })
        .await
    }
}

#[cfg(test)]
#[path = "lesson_situations_tests.rs"]
mod lesson_situations_tests;
