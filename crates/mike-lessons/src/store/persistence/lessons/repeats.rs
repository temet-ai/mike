use crate::lesson_cache::snapshot::Repeats;
use crate::store::persistence::PersistError;

const SAME_RULE_AT: f64 = 0.9;

pub async fn pairs(
    db: impl sqlx::PgExecutor<'_>,
    of: Option<&[i64]>,
) -> Result<Vec<(i64, i64)>, PersistError> {
    let rows = sqlx::query_file!(
        "src/store/persistence/lessons/repeats.sql",
        SAME_RULE_AT,
        of
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.older, row.newer)).collect())
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn lessons_that_repeat_another(self) -> Result<Repeats, PersistError> {
        crate::metrics::time_db("lessons_that_repeat_another", async move {
            let mut repeats = Repeats::new();
            for (older, newer) in pairs(&self.pool, None).await? {
                repeats.entry(older).or_default().insert(newer);
            }
            Ok(repeats)
        })
        .await
    }
}
