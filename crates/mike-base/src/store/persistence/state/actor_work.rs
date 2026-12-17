use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use super::super::{PersistError, PersistHandle};

#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct ActorWork {
    pub actor: String,
    pub ready: Option<i64>,
    pub running: Option<i64>,
    pub refused: Option<i64>,
    pub waiting: Option<i64>,
    pub scheduled: Option<i64>,
    pub left_out: Option<i64>,
    pub off: Option<i64>,
    pub failed: Option<i64>,
    pub oldest_ready_secs: Option<f64>,
    pub oldest_held_secs: Option<f64>,
    pub most_attempts: Option<i32>,
    pub completed: Option<i64>,
    pub useful: Option<i64>,
    pub last_useful_at: Option<DateTime<Utc>>,
    pub p50_secs: Option<f64>,
    pub p95_secs: Option<f64>,
    pub p99_secs: Option<f64>,
    pub calls: i64,
    pub refused_calls: i64,
    pub repeated_calls: i64,
    pub cost_usd: Option<f64>,
    pub calls_without_price: i64,
    pub cost_per_useful_usd: Option<f64>,
    pub detail: Option<Value>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, sqlx::FromRow)]
pub struct ActorProgress {
    pub actor: String,
    pub completed: Option<i64>,
    pub useful: Option<i64>,
    pub last_useful_at: Option<DateTime<Utc>>,
    pub p50_secs: Option<f64>,
    pub p95_secs: Option<f64>,
    pub p99_secs: Option<f64>,
    pub calls: i64,
    pub refused_calls: i64,
    pub repeated_calls: i64,
    pub cost_usd: Option<f64>,
    pub calls_without_price: i64,
    pub cost_per_useful_usd: Option<f64>,
    pub detail: Option<Value>,
}

const READ_ACTOR_WORK: &str = "SELECT actor, ready, running, refused, waiting, scheduled, left_out,
        off, failed, oldest_ready_secs, oldest_held_secs, most_attempts, completed, useful,
        last_useful_at, p50_secs, p95_secs, p99_secs, calls, refused_calls, repeated_calls,
        cost_usd, calls_without_price, cost_per_useful_usd, detail, problems
   FROM state.actor_work
  ORDER BY position, actor";

const READ_ACTOR_PROGRESS: &str = "SELECT actor, completed, useful, last_useful_at, p50_secs,
        p95_secs, p99_secs, calls, refused_calls, repeated_calls, cost_usd, calls_without_price,
        cost_per_useful_usd, detail
   FROM state.actor_progress($1, $2)
  ORDER BY actor";

impl PersistHandle {
    pub async fn read_actor_work(&self) -> Result<Vec<ActorWork>, PersistError> {
        crate::metrics::time_db("read_actor_work", async move {
            Ok(sqlx::query_as(READ_ACTOR_WORK)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }

    pub async fn read_actor_progress(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<ActorProgress>, PersistError> {
        crate::metrics::time_db("read_actor_progress", async move {
            Ok(sqlx::query_as(READ_ACTOR_PROGRESS)
                .bind(from)
                .bind(to)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }
}
