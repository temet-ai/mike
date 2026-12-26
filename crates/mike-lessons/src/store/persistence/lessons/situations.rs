use uuid::Uuid;

use crate::store::persistence::PersistError;

pub use crate::lesson_cache::LessonSituation;

const SITUATIONS: &str = "SELECT r.lesson_id, r.applied_mean::real[] AS applied_mean, r.applied_n,
                                 r.beside_mean::real[] AS beside_mean, r.beside_n
                            FROM memory.lesson_records_in_use r
                            JOIN memory.lessons l ON l.id = r.lesson_id
                           WHERE r.embedding_model = $1
                             AND l.retired_at IS NULL AND l.archived_at IS NULL";

#[derive(sqlx::FromRow)]
struct SituationRow {
    lesson_id: i64,
    applied_mean: Option<Vec<f32>>,
    applied_n: i32,
    beside_mean: Option<Vec<f32>>,
    beside_n: i32,
}

impl From<SituationRow> for LessonSituation {
    fn from(row: SituationRow) -> Self {
        Self {
            lesson_id: row.lesson_id,
            applied_mean: row.applied_mean,
            applied_n: row.applied_n,
            beside_mean: row.beside_mean,
            beside_n: row.beside_n,
        }
    }
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn lesson_situations(
        self,
        model: &str,
    ) -> Result<Vec<LessonSituation>, PersistError> {
        crate::metrics::time_db("lesson_situations", async move {
            let rows: Vec<SituationRow> = sqlx::query_as(SITUATIONS)
                .bind(model)
                .fetch_all(self.pool())
                .await?;
            Ok(rows.into_iter().map(LessonSituation::from).collect())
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
