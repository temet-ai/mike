use chrono::{DateTime, Utc};

pub const SIDE_CALL_SOURCE: &str = "side-call";

#[derive(Debug, Clone)]
pub struct SideCallRoster<'a> {
    pub session_id: i64,
    pub read_through: DateTime<Utc>,
    pub goal: &'a str,
    pub next_steps: &'a str,
    pub display_name: &'a str,
}
