use chrono::{DateTime, Utc};

use crate::session_state::{KindRule, LaunchedFor, Launcher, Lifecycle, SessionKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionView {
    pub session_id: i64,
    pub session_uuid: Option<uuid::Uuid>,
    pub kind: Option<SessionKind>,
    pub kind_rule: Option<KindRule>,
    pub launcher: Option<Launcher>,
    pub launched_for: LaunchedFor,
    pub lifecycle: Lifecycle,
    pub last_active_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub calls_24h: i64,
}

impl SessionView {
    pub fn unknown(session_id: i64) -> Self {
        Self {
            session_id,
            session_uuid: None,
            kind: None,
            kind_rule: None,
            launcher: None,
            launched_for: LaunchedFor::default(),
            lifecycle: Lifecycle::Active,
            last_active_at: None,
            ended_at: None,
            calls_24h: 0,
        }
    }

    pub fn ended(&self) -> bool {
        self.lifecycle == Lifecycle::Ended
    }

    pub fn quiet_for(&self, now: DateTime<Utc>) -> Option<chrono::Duration> {
        self.last_active_at.map(|at| now - at)
    }

    pub fn kind_ranked_above(&self, rank: u8) -> bool {
        self.kind_rule.is_some_and(|rule| rule.rank() > rank)
    }
}
