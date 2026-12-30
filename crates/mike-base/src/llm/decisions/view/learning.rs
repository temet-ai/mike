use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::llm::decisions::DecisionStore;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Learning {
    pub point: String,
    pub examples: i64,
    pub groups: i64,
    pub checked: i64,
    pub right: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Training {
    pub variant: String,
    pub axis: String,
    pub target: String,
    pub writer: String,
    pub source: String,
    pub observes: Option<String>,
    pub role: String,
    pub examples: i64,
    pub groups: i64,
    pub answered: i64,
    pub answered_right: i64,
    pub window_answered: i64,
    pub window_answered_right: i64,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Source {
    pub axis: String,
    pub source: String,
    pub version: i32,
    pub writer: String,
    pub role: String,
    pub observes: String,
    pub reason: String,
}

impl DecisionStore<'_> {
    pub async fn learning_by_point(
        &self,
        since: DateTime<Utc>,
        points: &[&str],
    ) -> Result<Vec<Learning>, PersistError> {
        let sql = include_str!("sql/learning.sql");
        self.over_points("decision_view_learning", sql, since, points)
            .await
    }

    pub async fn training_of(
        &self,
        point: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<Training>, PersistError> {
        let sql = include_str!("sql/training.sql");
        self.of_point("decision_view_training", sql, point, since)
            .await
    }

    pub async fn sources_of(&self, point: &str) -> Result<Vec<Source>, PersistError> {
        crate::metrics::time_db("decision_view_sources", async move {
            Ok(sqlx::query_as(include_str!("sql/sources.sql"))
                .bind(point)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }
}
