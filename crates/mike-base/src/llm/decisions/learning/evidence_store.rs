use std::collections::BTreeSet;

use super::benchmark::AllKnown;
use super::case::Evidence;
use super::run_store::Asked;
use crate::llm::decisions::by_default;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Today {
    pub model: String,
    pub as_replayed: String,
}

pub async fn evidence(
    persist: &PersistHandle,
    asked: &Asked,
    today: &Today,
    with_the_call: bool,
) -> Result<Vec<Evidence>, PersistError> {
    crate::metrics::time_db("learning_evidence", async {
        Ok(sqlx::query_as(include_str!("sql/evidence.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .bind(&today.as_replayed)
            .bind(with_the_call)
            .bind(&today.model)
            .bind(by_default::revision(&asked.point, &asked.variant, &asked.axis).is_some())
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn known_for_benchmarks(
    persist: &PersistHandle,
    asked: &Asked,
) -> Result<AllKnown, PersistError> {
    crate::metrics::time_db("learning_benchmark_keys", async {
        let known = sqlx::query_as(include_str!("sql/benchmark_keys.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .fetch_all(persist.pool())
            .await?;
        let rewrites: Vec<(i64, i64)> = sqlx::query_as(include_str!("sql/lesson_rewrites.sql"))
            .fetch_all(persist.pool())
            .await?;
        let draws = sqlx::query_as(include_str!("sql/draws.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .fetch_all(persist.pool())
            .await?;
        Ok(AllKnown::new(known, &rewrites, draws))
    })
    .await
}

pub async fn reserved_groups(persist: &PersistHandle) -> Result<BTreeSet<String>, PersistError> {
    crate::metrics::time_db("learning_reserved_groups", async {
        let names: Vec<String> =
            sqlx::query_scalar("SELECT group_key FROM decisions.learning_reserved_groups")
                .fetch_all(persist.pool())
                .await?;
        Ok(names.into_iter().collect())
    })
    .await
}
