use super::changes::Cause;
use crate::lesson_delivery::worked_example::is_worked_example;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct UntopicedLesson {
    pub id: i64,
    pub revision: i32,
    pub project_id: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct NearTopic {
    pub lesson_id: i64,
    pub topic: String,
    pub distance: f64,
    pub lessons: i64,
    pub example: String,
}

const NEAR_TOPICS: &str = "WITH near AS (
     SELECT u.id AS lesson_id, o.topic, (u.embedding <=> o.embedding)::float8 AS distance,
            count(*) OVER of_topic AS lessons,
            row_number() OVER (of_topic ORDER BY u.embedding <=> o.embedding, o.id) AS place,
            left(regexp_replace(btrim(o.text), '\\s+', ' ', 'g'), 100) AS example
       FROM memory.lessons u
       JOIN memory.lessons o
         ON o.project_id = u.project_id AND o.id <> u.id
        AND o.embedding_model = u.embedding_model
      WHERE u.id = ANY($1)
        AND u.embedding IS NOT NULL AND o.embedding IS NOT NULL
        AND o.topic IS NOT NULL AND o.archived_at IS NULL
        AND o.topic NOT LIKE 'shared:%' AND o.topic NOT LIKE 'verifier:%'
        AND o.topic NOT LIKE 'technique:%'
     WINDOW of_topic AS (PARTITION BY u.id, o.topic))
 SELECT lesson_id, topic, distance, lessons, example
   FROM near WHERE place = 1
  ORDER BY lesson_id, distance, topic";

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn renamed_topics(
        self,
        project_id: i64,
    ) -> Result<Vec<(String, String)>, PersistError> {
        crate::metrics::time_db("renamed_topics", async move {
            Ok(sqlx::query_as(
                "SELECT DISTINCT ON (c.old_value) c.old_value, c.new_value
                   FROM memory.lesson_changes c
                   JOIN memory.lessons l ON l.id = c.lesson_id AND l.project_id = $1
                  WHERE c.field = 'topic' AND c.old_value IS NOT NULL AND c.new_value IS NOT NULL
                  ORDER BY c.old_value, c.id DESC",
            )
            .bind(project_id)
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }

    pub async fn latest_prompt(self, session_id: i64) -> Result<Option<String>, PersistError> {
        crate::metrics::time_db("latest_prompt_for_recall", async move {
            Ok(sqlx::query_scalar::<_, Option<String>>(
                "SELECT user_prompt FROM memory.operator_turns
                  WHERE session_id = $1 ORDER BY id DESC LIMIT 1",
            )
            .bind(session_id)
            .fetch_optional(self.pool())
            .await?
            .flatten())
        })
        .await
    }

    pub async fn topics_of_near_lessons(
        self,
        lesson_ids: &[i64],
    ) -> Result<Vec<NearTopic>, PersistError> {
        crate::metrics::time_db("topics_of_near_lessons", async move {
            Ok(sqlx::query_as(NEAR_TOPICS)
                .bind(lesson_ids)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    pub(crate) async fn topic_catalog_generation(self) -> Result<i64, PersistError> {
        sqlx::query_scalar!(
            "SELECT generation FROM memory.change_generations WHERE name = $1",
            "lessons",
        )
        .fetch_optional(self.pool())
        .await?
        .ok_or_else(|| PersistError::DataInvariant("missing lessons generation".to_owned()))
    }

    pub async fn untopiced_lesson_batch(
        self,
        limit: i64,
    ) -> Result<Vec<UntopicedLesson>, PersistError> {
        crate::metrics::time_db("untopiced_lesson_batch", async move {
            let rows = sqlx::query_as(
                "WITH busiest AS (
                       SELECT l.project_id
                         FROM memory.lessons l
                         JOIN memory.lesson_stages ls
                           ON ls.id = l.stage_id AND ls.code IN ('daily', 'long_term')
                        WHERE l.archived_at IS NULL
                          AND l.topic IS NULL
                          AND l.project_id IS NOT NULL
                        GROUP BY l.project_id
                        ORDER BY count(*) DESC, l.project_id
                        LIMIT 1)
                   SELECT l.id, l.revision, l.project_id, l.text
                     FROM memory.lessons l
                     JOIN busiest b ON b.project_id = l.project_id
                     JOIN memory.lesson_stages ls
                       ON ls.id = l.stage_id AND ls.code IN ('daily', 'long_term')
                    WHERE l.archived_at IS NULL
                      AND l.topic IS NULL
                    ORDER BY l.id
                    LIMIT $1",
            )
            .bind(limit)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn project_topics(self, project_id: i64) -> Result<Vec<String>, PersistError> {
        crate::metrics::time_db("project_topics", async move {
            let rows = sqlx::query!(
                r#"SELECT DISTINCT l.topic AS "topic!"
                     FROM memory.lessons l
                    WHERE l.project_id = $1
                      AND l.topic IS NOT NULL
                      AND l.archived_at IS NULL
                      AND l.topic NOT LIKE 'shared:%'
                      AND l.topic NOT LIKE 'verifier:%'
                    ORDER BY 1"#,
                project_id
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| r.topic)
                .filter(|topic| !is_worked_example(Some(topic)))
                .collect())
        })
        .await
    }

    pub async fn set_lesson_topics(
        self,
        ids: &[i64],
        topics: &[String],
        cause: &Cause<'_>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("set_lesson_topics", async move {
            let mut tx = self.pool.begin().await?;
            cause.say(&mut tx).await?;
            let result = sqlx::query!(
                "UPDATE memory.lessons l
                    SET topic = v.topic
                   FROM unnest($1::bigint[], $2::text[]) AS v(id, topic)
                  WHERE l.id = v.id
                    AND l.topic IS NULL",
                ids,
                topics
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(result.rows_affected())
        })
        .await
    }
}
