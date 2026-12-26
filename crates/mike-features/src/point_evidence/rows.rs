use chrono::{DateTime, Utc};
use sqlx::FromRow;

#[derive(Debug, Clone, Default, FromRow)]
pub struct ProbeRow {
    pub session_id: i64,
    pub launcher: Option<String>,
    pub client: Option<String>,
    pub cwd: Option<String>,
    pub continued: bool,
    pub declared: Option<String>,
    pub project_path: String,
    pub first_turn_id: i64,
    pub first_prompt: Option<String>,
    pub decided_at: DateTime<Utc>,
    pub commits: i64,
    pub operator_prompts: i64,
    pub turns: i64,
    pub tool_calls: i64,
    pub edits: i64,
    pub commit_event_id: Option<i64>,
    pub commit_at: Option<DateTime<Utc>>,
    pub third_prompt_turn_id: Option<i64>,
    pub third_prompt_at: Option<DateTime<Utc>>,
    pub group_key: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct RestatedRow {
    pub turn_id: i64,
    pub session_id: i64,
    pub created_at: DateTime<Utc>,
    pub user_prompt: String,
    pub group_key: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct ExcuseRow {
    pub next_turn_id: i64,
    pub said_at: DateTime<Utc>,
    pub user_prompt: String,
    pub session_id: i64,
    pub reply_turn_id: i64,
    pub request_id: i64,
    pub category: String,
    pub matched_text: String,
    pub match_start: i32,
    pub match_end: i32,
    pub completed_at: Option<DateTime<Utc>>,
    pub findings: i64,
    pub reply: Option<String>,
    pub group_key: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct ReviewedRow {
    pub label_id: i64,
    pub turn_id: i64,
    pub session_id: i64,
    pub label: String,
    pub set_at: DateTime<Utc>,
    pub user_prompt: String,
    pub closing_reply: Option<String>,
    pub next_prompt: String,
    pub decided_at: DateTime<Utc>,
    pub group_key: String,
    pub origins: sqlx::types::Json<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone, FromRow)]
pub struct LandedRow {
    pub session_id: i64,
    pub decided_at: DateTime<Utc>,
    pub proof: String,
    pub landed_at: DateTime<Utc>,
    pub group_key: String,
    pub turn_ids: Vec<i64>,
}

#[derive(Debug, Clone, FromRow)]
pub struct BlindRow {
    pub check_id: i64,
    pub source: String,
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub question_key: String,
    pub item_key: String,
    pub group_key: String,
    pub session_id: Option<i64>,
    pub decided_at: DateTime<Utc>,
    pub answered_at: DateTime<Utc>,
    pub answer: String,
    pub incumbent: Option<String>,
    pub features: serde_json::Value,
}
