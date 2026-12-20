use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct ProjectWork {
    pub purpose: String,
    pub lessons_waiting: i64,
    pub waiting_since: Option<DateTime<Utc>>,
    pub due_at: Option<DateTime<Utc>>,
    pub attempts: i32,
    pub waits: i32,
    pub last_error: Option<String>,
    pub last_result: Option<String>,
    pub last_completed_at: Option<DateTime<Utc>>,
    pub holder_uuid: Option<Uuid>,
    pub holder_name: Option<String>,
    pub held_until: Option<DateTime<Utc>>,
    pub refused: Value,
    pub unanswered: Value,
    pub closed_at: Option<DateTime<Utc>>,
    pub closed_reason: Option<String>,
}

pub(super) async fn project_work(pool: &PgPool, project: i64) -> sqlx::Result<Vec<ProjectWork>> {
    sqlx::query_as(include_str!("project_work.sql"))
        .bind(project)
        .fetch_all(pool)
        .await
}
