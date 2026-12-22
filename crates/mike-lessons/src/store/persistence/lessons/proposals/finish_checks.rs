use chrono::{DateTime, Utc};

use super::{CorrectionCandidate, ProposalSource};
use crate::store::persistence::PersistError;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::operator_turns::vector_to_text_literal;

const FOUND_BY_THE_SESSION: &str =
    "The session found this missing when it was held before it stopped";

#[derive(Debug, Clone, Copy)]
pub struct FindSearch<'a> {
    pub project_id: i64,
    pub session_id: i64,
    pub embedding: &'a [f32],
    pub embedding_model: &'a str,
    pub since: DateTime<Utc>,
    pub max_distance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitingFind {
    pub turn_id: i64,
    pub other_session: bool,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn finish_check_finds(
        self,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("finish_check_finds", async move {
            Ok(sqlx::query_scalar!(
                "SELECT t.id
                   FROM memory.turn_facts f
                   JOIN memory.operator_turns t ON t.id = f.operator_turn_id
                  WHERE f.finish_check = 'found' AND t.created_at >= $1
                    AND EXISTS (SELECT 1 FROM memory.operator_turns p
                                 WHERE p.session_id = t.session_id AND p.closed_at IS NOT NULL
                                   AND p.start_request_id < t.start_request_id)
                  ORDER BY t.created_at, t.id
                  LIMIT $2",
                since,
                limit,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn reserve_find_call(self, ceiling: i64) -> Result<bool, PersistError> {
        if ceiling <= 0 {
            return Ok(false);
        }
        crate::metrics::time_db("reserve_find_call", async move {
            Ok(sqlx::query_scalar!(
                "INSERT INTO memory.lesson_proposer_daily_budget (day, consumed, finds_consumed)
                 VALUES ((clock_timestamp() AT TIME ZONE 'UTC')::date, 0, 1)
                 ON CONFLICT (day) DO UPDATE
                    SET finds_consumed = memory.lesson_proposer_daily_budget.finds_consumed + 1
                  WHERE memory.lesson_proposer_daily_budget.finds_consumed < $1
                 RETURNING day",
                ceiling,
            )
            .fetch_optional(&self.pool)
            .await?
            .is_some())
        })
        .await
    }

    pub async fn unread_finish_check_finds(
        self,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("unread_finish_check_finds", async move {
            Ok(sqlx::query_scalar!(
                "SELECT t.id
                   FROM memory.turn_facts f
                   JOIN memory.operator_turns t ON t.id = f.operator_turn_id
                   JOIN sessions.sessions s ON s.id = t.session_id
                  WHERE f.finish_check = 'found' AND t.created_at >= $1
                    AND s.project_id <> projects.sentinel_id()
                    AND EXISTS (SELECT 1 FROM memory.operator_turns p
                                 WHERE p.session_id = t.session_id AND p.closed_at IS NOT NULL
                                   AND p.start_request_id < t.start_request_id)
                    AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_jobs j
                                     WHERE j.finish_check_turn_id = t.id)
                    AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_evidence e
                                     WHERE e.finish_check_turn_id = t.id)
                  ORDER BY t.created_at, t.id
                  LIMIT $2",
                since,
                limit,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn finish_check_candidates(
        self,
        turn_ids: &[i64],
    ) -> Result<Vec<CorrectionCandidate>, PersistError> {
        crate::metrics::time_db("finish_check_candidates", async move {
            let rows = sqlx::query!(
                r#"SELECT t.id AS turn_id, t.session_id, s.project_id,
                          prior.id AS "prior_id!", prior.user_prompt
                     FROM memory.operator_turns t
                     JOIN sessions.sessions s ON s.id = t.session_id
                    CROSS JOIN LATERAL (
                          SELECT p.id, p.user_prompt
                            FROM memory.operator_turns p
                           WHERE p.session_id = t.session_id
                             AND p.start_request_id < t.start_request_id
                             AND p.closed_at IS NOT NULL
                           ORDER BY p.start_request_id DESC
                           LIMIT 1) prior
                    WHERE t.id = ANY($1)
                      AND s.project_id <> projects.sentinel_id()
                    ORDER BY t.created_at, t.id"#,
                turn_ids,
            )
            .fetch_all(&self.pool)
            .await?;
            let said_in: Vec<i64> = rows
                .iter()
                .flat_map(|row| [row.turn_id, row.prior_id])
                .collect();
            let answers = self.dossier().turn_answers(&said_in).await?;
            Ok(rows
                .into_iter()
                .filter_map(|row| {
                    Some(CorrectionCandidate {
                        source: ProposalSource::FinishCheck(row.turn_id),
                        operator_turn_id: row.prior_id,
                        session_id: row.session_id,
                        project_id: row.project_id,
                        confidence: 1.0,
                        rationale: FOUND_BY_THE_SESSION.to_owned(),
                        unmet_ask: String::new(),
                        user_prompt: row.user_prompt,
                        final_assistant_text: answers.get(&row.prior_id).cloned(),
                        correcting_message: Some(answers.get(&row.turn_id)?.clone()),
                    })
                })
                .collect())
        })
        .await
    }

    pub async fn waiting_finds_like(
        self,
        search: FindSearch<'_>,
    ) -> Result<Vec<WaitingFind>, PersistError> {
        crate::metrics::time_db("waiting_finds_like", async move {
            Ok(sqlx::query_as!(
                WaitingFind,
                r#"SELECT t.id AS turn_id, t.session_id <> $2 AS "other_session!"
                     FROM memory.lesson_proposal_jobs j
                     JOIN memory.operator_turns t ON t.id = j.finish_check_turn_id
                     JOIN sessions.sessions s ON s.id = t.session_id
                    WHERE j.status = 'awaiting_repeat'
                      AND s.project_id = $1
                      AND t.created_at >= $3
                      AND j.rule_embedding_model = $4
                      AND (j.rule_embedding <=> $5::text::vector) <= $6
                    ORDER BY t.id"#,
                search.project_id,
                search.session_id,
                search.since,
                search.embedding_model,
                vector_to_text_literal(search.embedding),
                f64::from(search.max_distance),
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn await_repeat(
        self,
        turn_id: i64,
        embedding: &[f32],
        embedding_model: &str,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("await_repeat", async move {
            sqlx::query!(
                "UPDATE memory.lesson_proposal_jobs
                    SET status = 'awaiting_repeat', rule_embedding = $2::text::vector,
                        rule_embedding_model = $3, updated_at = now()
                  WHERE finish_check_turn_id = $1 AND status = 'awaiting_embedding'",
                turn_id,
                vector_to_text_literal(embedding),
                embedding_model,
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn give_finds_to_lesson(
        self,
        lesson_id: i64,
        turn_ids: &[i64],
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("give_finds_to_lesson", async move {
            Ok(sqlx::query!(
                "WITH taken AS (
                     UPDATE memory.lesson_proposal_jobs
                        SET status = 'applied', updated_at = now()
                      WHERE finish_check_turn_id = ANY($2) AND status = 'awaiting_repeat'
                     RETURNING finish_check_turn_id, candidate, proposed, \"similar\", model,
                               cost_usd, generation_id)
                 INSERT INTO memory.lesson_proposal_evidence
                        (lesson_id, finish_check_turn_id, operator_turn_id, similar_corrections,
                         model, cost_usd, generation_id, reason)
                 SELECT $1, finish_check_turn_id, (candidate ->> 'operator_turn_id')::bigint,
                        \"similar\", model, cost_usd, generation_id, proposed ->> 'reason'
                   FROM taken
                 ON CONFLICT (finish_check_turn_id) DO NOTHING",
                lesson_id,
                turn_ids,
            )
            .execute(&self.pool)
            .await?
            .rows_affected())
        })
        .await
    }
}
