use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::llm::decisions::DecisionStore;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Due {
    pub point: String,
    pub kind: String,
    pub reason: Option<String>,
    pub times: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct FleetMode {
    #[serde(skip)]
    pub point: String,
    pub fleet: String,
    pub worker: Option<String>,
    pub mode: String,
}

#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Attempted {
    pub point: String,
    pub reused: i64,
    pub by_fit: i64,
    pub breaker_open: i64,
    pub cancelled: i64,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct EffectCount {
    #[serde(skip)]
    pub point: String,
    pub consumer: String,
    pub action: String,
    pub recorded: i64,
    pub delivered: i64,
    pub not_delivered: i64,
    pub overridden: i64,
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Gap {
    pub point: String,
    pub lost: i64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TraceAnswer {
    pub method: String,
    pub decides: bool,
    pub answer: Option<String>,
    pub probability: Option<f64>,
    pub artifact_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TraceUse {
    pub consumer: String,
    pub action: String,
    pub effective: Option<Value>,
    pub overridden_by: Option<String>,
    pub destination: Option<String>,
    pub status: String,
    pub receipt: Option<String>,
    pub failure: Option<String>,
    pub delivered_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TraceLater {
    pub state: String,
    pub value: Option<String>,
    pub writer: String,
    pub source: String,
    pub at: DateTime<Utc>,
    pub detail: Value,
    pub proven: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TraceItem {
    pub question_key: String,
    pub item: String,
    pub left_out_by: Option<String>,
    pub score: Option<f64>,
    pub answers: Vec<TraceAnswer>,
    pub uses: Vec<TraceUse>,
    pub later: Vec<TraceLater>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Trace {
    pub missing: Vec<String>,
    pub cut: Vec<String>,
    pub sources: Vec<Value>,
    pub items: Vec<TraceItem>,
    pub uses_of_the_call: Vec<TraceUse>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Traced {
    pub due: Vec<Due>,
    pub attempts: Vec<Attempted>,
    pub effects: Vec<EffectCount>,
    pub gaps: Vec<Gap>,
}

impl DecisionStore<'_> {
    async fn over_points<T>(
        &self,
        name: &'static str,
        sql: &'static str,
        since: DateTime<Utc>,
        points: &[&str],
    ) -> Result<Vec<T>, PersistError>
    where
        T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin,
    {
        crate::metrics::time_db(name, async move {
            Ok(sqlx::query_as(sql)
                .bind(since)
                .bind(points)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn due_by_point(
        &self,
        since: DateTime<Utc>,
        points: &[&str],
    ) -> Result<Vec<Due>, PersistError> {
        let sql = include_str!("sql/due.sql");
        self.over_points("decision_view_due", sql, since, points)
            .await
    }

    pub async fn fleet_modes(&self) -> Result<Vec<FleetMode>, PersistError> {
        crate::metrics::time_db("decision_view_fleet_modes", async move {
            Ok(sqlx::query_as(include_str!("sql/fleet_modes.sql"))
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }

    pub async fn traced_by_point(
        &self,
        since: DateTime<Utc>,
        points: &[&str],
    ) -> Result<Traced, PersistError> {
        let (due, attempts, effects, gaps) = tokio::try_join!(
            self.due_by_point(since, points),
            self.over_points(
                "decision_view_attempts",
                include_str!("sql/attempts.sql"),
                since,
                points
            ),
            self.over_points(
                "decision_view_effects",
                include_str!("sql/effects.sql"),
                since,
                points
            ),
            self.over_points(
                "decision_view_gaps",
                include_str!("sql/gaps.sql"),
                since,
                points
            ),
        )?;
        Ok(Traced {
            due,
            attempts,
            effects,
            gaps,
        })
    }

    pub async fn trace_of_record(&self, id: i64) -> Result<Option<Trace>, PersistError> {
        crate::metrics::time_db("decision_view_trace", async move {
            let found: Option<sqlx::types::Json<Trace>> =
                sqlx::query_scalar(include_str!("sql/trace.sql"))
                    .bind(id)
                    .bind(super::review::SOURCE)
                    .fetch_optional(self.0.pool())
                    .await?;
            Ok(found.map(|trace| trace.0))
        })
        .await
    }
}
