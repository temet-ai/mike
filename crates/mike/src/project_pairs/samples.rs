use std::collections::HashSet;

use crate::store::persistence::{PersistError, PersistHandle};

const CHANCE: f64 = 0.2;
const HELD_DAYS: i32 = 14;

pub(crate) async fn held_among(
    persist: &PersistHandle,
    pair_keys: &[String],
) -> Result<HashSet<String>, PersistError> {
    if pair_keys.is_empty() {
        return Ok(HashSet::new());
    }
    crate::metrics::time_db("project_pair_samples", async {
        sqlx::query(include_str!("enter_samples.sql"))
            .bind(pair_keys)
            .bind(CHANCE)
            .bind(HELD_DAYS)
            .execute(persist.pool())
            .await?;
        let held: Vec<String> = sqlx::query_scalar(
            "SELECT g.pair_key FROM unnest($1::text[]) AS g(pair_key)
              WHERE projects.pair_is_held(g.pair_key)",
        )
        .bind(pair_keys)
        .fetch_all(persist.pool())
        .await?;
        Ok(held.into_iter().collect())
    })
    .await
}

pub(crate) async fn release(persist: &PersistHandle) -> Result<u64, PersistError> {
    crate::metrics::time_db("project_pair_release", async {
        Ok(sqlx::query(
            "UPDATE projects.pair_samples SET released_at = now()
              WHERE is_held AND released_at IS NULL AND projects.pair_is_held(pair_key)",
        )
        .execute(persist.pool())
        .await?
        .rows_affected())
    })
    .await
}

#[cfg(test)]
#[path = "samples_db_tests.rs"]
mod tests;
