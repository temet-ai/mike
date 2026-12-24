use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImprovementSummary {
    pub lessons_approved_7d: i64,
    pub lessons_rejected_7d: i64,
}

impl crate::store::persistence::eval_repo::EvalDb<'_> {
    pub async fn improvement_counts(self) -> Result<ImprovementSummary, PersistError> {
        crate::metrics::time_db("improvement_counts", async move {
            Ok(sqlx::query_as!(
                ImprovementSummary,
                r#"SELECT count(*) FILTER (WHERE cl.new_value ->> 'stage' = 'daily') AS "lessons_approved_7d!",
                          count(*) FILTER (WHERE cl.new_value ->> 'stage' = 'archived') AS "lessons_rejected_7d!"
                     FROM config.change_log cl
                    WHERE cl.subject_kind = 'lesson_decision'
                      AND cl.changed_at >= NOW() - interval '7 days'"#,
            )
            .fetch_one(&self.pool)
            .await?)
        })
        .await
    }
}
