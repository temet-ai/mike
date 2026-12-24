use std::collections::HashSet;

use crate::store::persistence::PersistError;

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn shared_lessons_covered_here(self) -> Result<HashSet<i64>, PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(HashSet::new());
        };
        crate::metrics::time_db("shared_lessons_covered_here", async move {
            let ids = sqlx::query_file_scalar!(
                "src/store/persistence/lessons/shared_coverage.sql",
                machine
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(ids.into_iter().collect())
        })
        .await
    }
}
