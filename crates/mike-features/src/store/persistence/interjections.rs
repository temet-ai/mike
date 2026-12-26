pub mod reads;

use chrono::{DateTime, Utc};

use super::PersistError;
use crate::session_state::interjection::program_codes;
use crate::wire::genuine::PromptAuthor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnOpening {
    pub opened_by: Option<String>,
    pub first_of_session: bool,
}

impl TurnOpening {
    pub fn author(&self) -> PromptAuthor {
        match self.opened_by.as_deref() {
            None | Some("operator") => PromptAuthor::Person,
            Some("launcher") => PromptAuthor::Launcher,
            Some("agent") => PromptAuthor::Peer,
            Some(_) => PromptAuthor::Harness,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PastInterjection {
    pub request_id: i64,
    pub session_id: i64,
    pub prompt: String,
    pub launcher: Option<String>,
    pub launched_for: Option<serde_json::Value>,
}

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn turn_opening(self, request_id: i64) -> Result<Option<TurnOpening>, PersistError> {
        crate::metrics::time_db("turn_opening", async move {
            Ok(sqlx::query_as!(
                TurnOpening,
                r#"SELECT t.opened_by,
                          NOT EXISTS (SELECT 1 FROM memory.operator_turns earlier
                                       WHERE earlier.session_id = t.session_id
                                         AND earlier.start_request_id < t.start_request_id)
                              AS "first_of_session!"
                     FROM memory.operator_turns t
                    WHERE t.start_request_id = $1"#,
                request_id,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn record_interjection(
        self,
        request_id: i64,
        text: &str,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("record_interjection", async move {
            Ok(sqlx::query_scalar!(
                r#"WITH added AS (
                       INSERT INTO memory.interjections (session_id, request_id, text, created_at)
                       SELECT r.session_id, r.id, $2, r.created_at
                         FROM requests.requests r
                        WHERE r.id = $1
                       ON CONFLICT (request_id) DO NOTHING
                       RETURNING kind)
                   SELECT kind IS NULL AS "unclassified!" FROM added
                   UNION ALL
                   SELECT kind IS NULL FROM memory.interjections WHERE request_id = $1"#,
                request_id,
                text,
            )
            .fetch_optional(&self.pool)
            .await?
            .unwrap_or(false))
        })
        .await
    }

    pub async fn set_interjection_kind(
        self,
        request_id: i64,
        kind: &str,
        probability: f64,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("set_interjection_kind", async move {
            sqlx::query!(
                "UPDATE memory.interjections
                    SET kind = $2, probability = $3, classified_at = now()
                  WHERE request_id = $1
                    AND kind IS NULL",
                request_id,
                kind,
                probability as f32,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn opened_by_interjection(self, turn_id: i64) -> Result<bool, PersistError> {
        crate::metrics::time_db("opened_by_interjection", async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1
                                    FROM memory.operator_turns t
                                    JOIN memory.interjections i ON i.request_id = t.start_request_id
                                   WHERE t.id = $1) AS "opened!""#,
                turn_id,
            )
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn turn_before(
        self,
        session_id: i64,
        request_id: i64,
    ) -> Result<Option<i64>, PersistError> {
        crate::metrics::time_db("turn_before", async move {
            Ok(sqlx::query_scalar!(
                "SELECT t.id
                   FROM memory.operator_turns t
                  WHERE t.session_id = $1
                    AND t.start_request_id < $2
                  ORDER BY t.start_request_id DESC
                  LIMIT 1",
                session_id,
                request_id,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn interjections_without_a_kind(
        self,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<PastInterjection>, PersistError> {
        crate::metrics::time_db("interjections_without_a_kind", async move {
            Ok(sqlx::query_as!(
                PastInterjection,
                "WITH asked AS (
                     SELECT r.request_id, max(r.created_at) AS last_at
                       FROM decisions.records r
                      WHERE r.point = $3
                        AND r.created_at >= $1
                      GROUP BY r.request_id)
                 SELECT i.request_id, i.session_id, i.text AS prompt, s.launcher, s.launched_for
                   FROM memory.interjections i
                   JOIN sessions.sessions s ON s.id = i.session_id
                   LEFT JOIN asked a ON a.request_id = i.request_id
                  WHERE i.created_at >= $1
                    AND i.kind IS NULL
                  ORDER BY a.last_at NULLS FIRST, i.request_id
                  LIMIT $2",
                since,
                limit,
                crate::steerer::correction_classifier::POINT,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn past_interjections(
        self,
        from: DateTime<Utc>,
        after_request_id: i64,
        limit: i64,
    ) -> Result<Vec<PastInterjection>, PersistError> {
        crate::metrics::time_db("past_interjections", async move {
            Ok(sqlx::query_as!(
                PastInterjection,
                r#"SELECT r.id AS "request_id!", s.id AS "session_id!",
                          r.human_prompt AS "prompt!", s.launcher, s.launched_for
                     FROM memory.operator_turns t
                     JOIN sessions.sessions s ON s.id = t.session_id
                     JOIN requests.requests r ON r.id = t.start_request_id
                    WHERE t.created_at >= $1
                      AND t.start_request_id > $2
                      AND s.launcher = ANY($4)
                      AND t.opened_by = 'operator'
                      AND EXISTS (SELECT 1 FROM memory.operator_turns earlier
                                   WHERE earlier.session_id = t.session_id
                                     AND earlier.start_request_id < t.start_request_id)
                      AND NOT EXISTS (SELECT 1 FROM memory.interjections i
                                       WHERE i.request_id = t.start_request_id
                                         AND i.kind IS NOT NULL)
                    ORDER BY t.start_request_id
                    LIMIT $3"#,
                from,
                after_request_id,
                limit,
                &program_codes(),
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}

#[cfg(test)]
#[path = "interjections_tests.rs"]
mod tests;
