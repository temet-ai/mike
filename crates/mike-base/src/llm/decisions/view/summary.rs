use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::llm::decisions::DecisionStore;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Newest {
    pub point: String,
    pub asked_at: DateTime<Utc>,
    pub question_set: String,
    pub model: String,
    pub model_requested: String,
    pub applied_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Volume {
    pub point: String,
    pub asked: i64,
    pub answered: i64,
    pub applied: i64,
    pub timeouts: i64,
    pub refused: i64,
    pub errors: i64,
    pub timed: i64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct KindShare {
    pub point: String,
    pub kind: String,
    pub total: i64,
    pub right: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct RetiredPoint {
    pub point: String,
    pub records: i64,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    pub question_sets: Vec<String>,
    pub labelled: i64,
}

impl DecisionStore<'_> {
    pub async fn newest_by_point(&self, points: &[&str]) -> Result<Vec<Newest>, PersistError> {
        crate::metrics::time_db("decision_view_newest", async move {
            Ok(sqlx::query_as(include_str!("sql/newest.sql"))
                .bind(points)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn volume_by_point(
        &self,
        since: DateTime<Utc>,
        newest: &[Newest],
    ) -> Result<Vec<Volume>, PersistError> {
        let points: Vec<&str> = newest.iter().map(|n| n.point.as_str()).collect();
        let models: Vec<&str> = newest.iter().map(|n| n.model_requested.as_str()).collect();
        crate::metrics::time_db("decision_view_volume", async move {
            Ok(sqlx::query_as(include_str!("sql/volume.sql"))
                .bind(since)
                .bind(points)
                .bind(models)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn label_shares(
        &self,
        since: DateTime<Utc>,
        points: &[&str],
    ) -> Result<Vec<KindShare>, PersistError> {
        crate::metrics::time_db("decision_view_labels", async move {
            Ok(sqlx::query_as(include_str!("sql/labels.sql"))
                .bind(since)
                .bind(points)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn retired_points(&self, points: &[&str]) -> Result<Vec<RetiredPoint>, PersistError> {
        crate::metrics::time_db("decision_view_retired", async move {
            Ok(sqlx::query_as(include_str!("sql/retired.sql"))
                .bind(points)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }
}
