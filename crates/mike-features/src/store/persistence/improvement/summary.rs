use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImprovementSummary {
    pub candidates_waiting: i64,
    pub directive_proposals_waiting: i64,
    pub lessons_approved_7d: i64,
    pub lessons_rejected_7d: i64,
    pub proposals_decided_7d: i64,
    pub proposals_approved_7d: i64,
    pub proposals_rejected_7d: i64,
}

impl crate::store::persistence::eval_repo::EvalDb<'_> {
    pub async fn improvement_counts(self) -> Result<ImprovementSummary, PersistError> {
        crate::metrics::time_db("improvement_counts", async move {
            Ok(sqlx::query_as!(
                ImprovementSummary,
                r#"WITH cand AS (
                       SELECT count(*) AS n FROM memory.lessons l
                         JOIN memory.lesson_stages ls ON ls.id = l.stage_id
                         JOIN memory.lesson_sources lsrc ON lsrc.id = l.source_id
                        WHERE ls.code = 'raw' AND lsrc.code = 'judge'
                   ),
                   waiting AS (
                       SELECT count(*) AS n FROM memory.directive_proposals WHERE status = 'open'
                   ),
                   decisions AS (
                       SELECT count(*) FILTER (WHERE cl.new_value ->> 'stage' = 'daily') AS approved,
                              count(*) FILTER (WHERE cl.new_value ->> 'stage' = 'archived') AS rejected
                         FROM config.change_log cl
                        WHERE cl.subject_kind = 'lesson_decision'
                          AND cl.changed_at >= NOW() - interval '7 days'
                   ),
                   decided AS (
                       SELECT count(*) AS decided,
                              count(*) FILTER (WHERE status = 'approved') AS approved,
                              count(*) FILTER (WHERE status = 'rejected') AS rejected
                         FROM memory.directive_proposals
                        WHERE status IN ('approved', 'rejected')
                          AND decided_at >= NOW() - interval '7 days'
                   )
                   SELECT cand.n AS "candidates_waiting!", waiting.n AS "directive_proposals_waiting!",
                          decisions.approved AS "lessons_approved_7d!",
                          decisions.rejected AS "lessons_rejected_7d!",
                          decided.decided AS "proposals_decided_7d!",
                          decided.approved AS "proposals_approved_7d!",
                          decided.rejected AS "proposals_rejected_7d!"
                     FROM cand, waiting, decisions, decided"#,
            )
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }
}
