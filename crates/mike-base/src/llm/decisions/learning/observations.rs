use std::collections::BTreeMap;

use chrono::DateTime;
use serde_json::Value;

use super::{NewExample, SyncScope, Synced, example};
use crate::llm::decisions::store;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "session_observation_v1";
pub const SOURCE_VERSION: i32 = 1;

#[derive(sqlx::FromRow)]
struct Reading {
    question_key: String,
    state: Option<Value>,
    #[sqlx(flatten)]
    row: NewExample,
}

impl Reading {
    fn inputs(mut self) -> Option<NewExample> {
        if let Some(state) = self.state {
            self.row.features = super::features_of(&self.question_key, &state);
        }
        self.row
            .features
            .as_object()
            .filter(|fields| !fields.is_empty())?;
        example::checked(std::slice::from_ref(&self.row)).ok()?;
        Some(self.row)
    }
}

pub async fn sync(persist: &PersistHandle) -> Result<Synced, PersistError> {
    let examples: Vec<Reading> = sqlx::query_as(include_str!("sql/session_observations.sql"))
        .bind(SOURCE)
        .fetch_all(persist.pool())
        .await?;
    let previous: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT point FROM decisions.learning_examples
          WHERE source = $1 AND source_version = 1",
    )
    .bind(SOURCE)
    .fetch_all(persist.pool())
    .await?;
    let mut by_point: BTreeMap<String, Vec<NewExample>> =
        previous.into_iter().map(|p| (p, Vec::new())).collect();
    let mut counts = Synced::default();
    for reading in examples {
        if let Some(row) = reading.inputs() {
            by_point.entry(row.point.clone()).or_default().push(row);
        } else {
            counts.refused += 1;
        }
    }
    for (point, rows) in by_point {
        let scope = SyncScope {
            point,
            source: SOURCE.to_owned(),
            source_version: SOURCE_VERSION,
            since: DateTime::UNIX_EPOCH,
        };
        counts = counts.and(store(persist).sync_learning_examples(&scope, &rows).await?);
    }
    if counts.written() > 0 || counts.refused > 0 {
        tracing::info!(
            ?counts,
            "learning: checked observations from session notebooks"
        );
    }
    Ok(counts)
}

#[cfg(test)]
#[path = "observations_tests.rs"]
mod tests;
