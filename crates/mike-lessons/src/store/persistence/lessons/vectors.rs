use super::ChangeMark;
use crate::store::persistence::PersistError;

struct LessonVectors;

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn injectable_lesson_vectors_fingerprint(self) -> Result<ChangeMark, PersistError> {
        self.kept_generation::<LessonVectors, _, _, _>(|| {
            self.read_injectable_lesson_vectors_fingerprint()
        })
        .await
    }

    async fn read_injectable_lesson_vectors_fingerprint(self) -> Result<ChangeMark, PersistError> {
        crate::metrics::time_db("injectable_lesson_vectors_fingerprint", async move {
            let fingerprint = sqlx::query_as!(
                ChangeMark,
                r#"SELECT generation AS "generation!", 0::bigint AS "expired!"
                     FROM memory.change_generations
                    WHERE name = 'lessons'"#
            )
            .fetch_one(self.pool())
            .await?;
            Ok(fingerprint)
        })
        .await
    }

    pub async fn latest_turn_texts(
        self,
        session: uuid::Uuid,
    ) -> Result<Option<(String, String)>, PersistError> {
        crate::metrics::time_db("latest_turn_texts", async move {
            let row = sqlx::query!(
                r#"SELECT left(t.user_prompt, 8000) AS ask,
                          right(said.answer, 4000) AS answer
                     FROM (
                         SELECT ot.id, ot.user_prompt
                           FROM memory.operator_turns ot
                           JOIN sessions.sessions s ON s.id = ot.session_id
                          WHERE s.session_uuid = $1
                            AND ot.closed_at IS NOT NULL
                            AND (ot.opened_by IS NULL OR ot.opened_by = 'operator')
                          ORDER BY ot.created_at DESC
                          LIMIT 1
                     ) t
                     LEFT JOIN LATERAL memory.turn_answers(ARRAY[t.id]) said ON true"#,
                session
            )
            .fetch_optional(self.pool())
            .await?;
            Ok(row.map(|r| (r.ask.unwrap_or_default(), r.answer.unwrap_or_default())))
        })
        .await
    }

    pub async fn injectable_lesson_vectors(
        self,
        model: &str,
    ) -> Result<Vec<(i64, Vec<f32>)>, PersistError> {
        let model = model.to_owned();
        crate::metrics::time_db("injectable_lesson_vectors", async move {
            let rows = sqlx::query!(
                r#"SELECT id, embedding::real[] AS "embedding!: Vec<f32>"
                     FROM memory.lessons
                    WHERE embedding_model = $1 AND embedding IS NOT NULL AND archived_at IS NULL"#,
                model
            )
            .fetch_all(self.pool())
            .await?;
            Ok(rows
                .into_iter()
                .map(|row| (row.id, row.embedding))
                .collect())
        })
        .await
    }
}
