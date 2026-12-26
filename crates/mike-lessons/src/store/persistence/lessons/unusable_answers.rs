use serde_json::Value;

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnusableAnswers {
    pub for_three_days: bool,
    pub waits: bool,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn lessons_waiting_after_unusable_answers(
        self,
        point: &str,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("lessons_waiting_after_unusable_answers", async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT q.lesson_id AS "lesson_id!"
                     FROM (SELECT substring(k.key FROM '[0-9]+$')::bigint AS lesson_id, r.created_at
                             FROM decisions.records r
                            CROSS JOIN LATERAL jsonb_object_keys(r.questions) AS k(key)
                            WHERE r.point = $1
                              AND r.mode = 'on'
                              AND (r.outcome IN ('ok', 'schema_error', 'timeout')
                                   OR r.outcome = 'http_error' AND r.http_status IN (400, 413, 422))
                              AND r.created_at > now() - interval '7 days') q
                    WHERE q.lesson_id IS NOT NULL
                    GROUP BY q.lesson_id
                   HAVING max(q.created_at) > now()
                          - least(interval '1 day', interval '5 minutes' * (2 ^ least(count(*), 10)))"#,
                point
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn unusable_answers_to(
        self,
        point: &str,
        state: &Value,
    ) -> Result<UnusableAnswers, PersistError> {
        crate::metrics::time_db("unusable_answers_to", async move {
            Ok(sqlx::query_as!(
                UnusableAnswers,
                r#"SELECT COALESCE(min(r.created_at) <= now() - interval '3 days', false) AS "for_three_days!",
                          COALESCE(max(r.created_at) > now()
                              - least(interval '1 day', interval '5 minutes' * (2 ^ least(count(*), 10))),
                              false) AS "waits!"
                     FROM decisions.records r
                    WHERE r.point = $1
                      AND r.mode = 'on'
                      AND (r.outcome IN ('ok', 'schema_error', 'timeout')
                           OR r.outcome = 'http_error' AND r.http_status IN (400, 413, 422))
                      AND r.created_at > now() - interval '7 days'
                      AND r.state = $2"#,
                point,
                state
            )
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }
}
