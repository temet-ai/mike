use chrono::{DateTime, Utc};
use sqlx::QueryBuilder;
use sqlx::postgres::Postgres;

use super::JudgeCandidateRow;
use crate::store::persistence::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn operator_turn_outcome_summary(
        &self,
        project: Option<&str>,
        since: Option<DateTime<Utc>>,
        until: Option<DateTime<Utc>>,
    ) -> Result<Vec<(String, bool, i64)>, PersistError> {
        crate::metrics::time_db("operator_turn_outcome_summary", async move {
            let mut query: QueryBuilder<Postgres> = QueryBuilder::new(
                "SELECT o.code,
                        COALESCE(t.outcome_source = 'frustration_close', false) AS frustration_close,
                        COUNT(*)::bigint AS c
                   FROM memory.operator_turns t
                   JOIN projects.projects p ON p.id = t.project_id
                   JOIN memory.turn_outcomes o ON o.id = t.outcome_id
                  WHERE true",
            );
            if let Some(project_id) = self.project_filter(project).await? {
                query
                    .push(" AND COALESCE(p.merged_into_id, p.id) = ")
                    .push_bind(project_id);
            }
            if let Some(since) = since {
                query.push(" AND t.created_at >= ").push_bind(since);
            }
            if let Some(until) = until {
                query.push(" AND t.created_at < ").push_bind(until);
            }
            query.push(" GROUP BY 1, 2 ORDER BY 1 ASC, 2 ASC");
            let rows = query
                .build_query_as::<(String, bool, i64)>()
                .fetch_all(&self.pool)
                .await?;
            Ok(rows)
        })
        .await
    }

    pub async fn claim_unjudged_turns(
        &self,
        batch: i64,
        rubric_version: &str,
    ) -> Result<Vec<JudgeCandidateRow>, PersistError> {
        crate::metrics::time_db("claim_unjudged_turns", async move {
            let rows = sqlx::query_as!(
                JudgeCandidateRow,
                r#"SELECT t.id                                        AS turn_id,
                          COALESCE(t.user_prompt, '')           AS "user_prompt!",
                          COALESCE(said.answer, '')             AS "final_assistant_text!",
                          COALESCE(t.tool_call_count, 0)::int   AS "tool_call_count!",
                          COALESCE(t.tool_error_count, 0)::int  AS "tool_error_count!"
                     FROM memory.operator_turns t
                     JOIN sessions.sessions s ON s.id = t.session_id
                     JOIN sessions.session_lifecycle l ON l.session_id = t.session_id
                     LEFT JOIN LATERAL memory.turn_answers(ARRAY[t.id]) said ON true
                    WHERE t.closed_at   IS NOT NULL
                      AND ($3::bigint IS NULL OR t.id=$3)
                      AND t.outcome_id  = 1
                      AND (t.opened_by IS NULL OR t.opened_by = 'operator')
                      AND (t.judge_rubric_version IS NULL OR t.judge_rubric_version <> $1)
                      AND t.judge_failure_reason IS DISTINCT FROM 'permanent'
                      AND (t.judge_next_attempt_at IS NULL OR t.judge_next_attempt_at <= NOW())
                      AND coalesce(s.kind, 'unknown') IN ('interactive', 'stage', 'unknown')
                      AND l.last_active_at > NOW() - interval '24 hours'
                    ORDER BY t.closed_at DESC
                    LIMIT $2"#,
                rubric_version,
                batch,
                crate::scoped_work::execution::current().and_then(|i| i.claim.input_turn_id),
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }
}
