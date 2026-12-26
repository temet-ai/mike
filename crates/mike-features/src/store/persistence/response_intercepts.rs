use uuid::Uuid;

use super::PersistError;

impl crate::store::persistence::proxy_repo::ProxyDb<'_> {
    pub async fn insert_response_intercept(
        self,
        session_uuid: Uuid,
        request_id: Option<i64>,
        outcome: &str,
        subject: Option<&str>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("insert_response_intercept", async move {
            let done = sqlx::query!(
                "INSERT INTO requests.response_intercepts (session_id, request_id, outcome, subject)
                 SELECT s.id, $2, $3, $4
                   FROM sessions.sessions s
                  WHERE s.session_uuid = $1",
                session_uuid,
                request_id,
                outcome,
                subject,
            )
            .execute(&self.pool)
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn store_response_cut(
        self,
        request_id: i64,
        word: &str,
        word_start: usize,
        sentence: &str,
    ) -> Result<u64, PersistError> {
        let start = i32::try_from(word_start).unwrap_or(i32::MAX);
        crate::metrics::time_db("store_response_cut", async move {
            Ok(sqlx::query(
                "INSERT INTO requests.response_cuts (request_id, word, word_start, sentence)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (request_id) DO NOTHING",
            )
            .bind(request_id)
            .bind(word)
            .bind(start)
            .bind(sentence)
            .execute(&self.pool)
            .await?
            .rows_affected())
        })
        .await
    }

    pub async fn judge_response_cut(
        self,
        request_id: i64,
        weasel: bool,
        probability: f64,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("judge_response_cut", async move {
            Ok(sqlx::query(
                "UPDATE requests.response_cuts
                    SET judged_weasel = $2, judged_probability = $3::float8::real, judged_at = now()
                  WHERE request_id = $1",
            )
            .bind(request_id)
            .bind(weasel)
            .bind(probability)
            .execute(&self.pool)
            .await?
            .rows_affected())
        })
        .await
    }
}
