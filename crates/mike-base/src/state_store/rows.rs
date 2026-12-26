use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MemoKind {
    LessonScore,
    LessonChoice,
    SteerDebounce,
    VerdictDeferred,
    RosterDelivered,
    NoticesSeen,
    AgentLessonsClient,
    AgentLessonsProxy,
    Wake,
    FilterReplay,
    ClientTake,
    LessonDecided,
    SideCallBackoff,
    SupplyHold,
    CodexContext,
    LessonAssignment,
}

impl MemoKind {
    pub const ALL: [MemoKind; 16] = [
        MemoKind::LessonScore,
        MemoKind::LessonChoice,
        MemoKind::SteerDebounce,
        MemoKind::VerdictDeferred,
        MemoKind::RosterDelivered,
        MemoKind::NoticesSeen,
        MemoKind::AgentLessonsClient,
        MemoKind::AgentLessonsProxy,
        MemoKind::Wake,
        MemoKind::FilterReplay,
        MemoKind::ClientTake,
        MemoKind::LessonDecided,
        MemoKind::SideCallBackoff,
        MemoKind::SupplyHold,
        MemoKind::CodexContext,
        MemoKind::LessonAssignment,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            MemoKind::LessonScore => "lesson_score",
            MemoKind::LessonChoice => "lesson_choice",
            MemoKind::SteerDebounce => "steer_debounce",
            MemoKind::VerdictDeferred => "verdict_deferred",
            MemoKind::RosterDelivered => "roster_delivered",
            MemoKind::NoticesSeen => "notices_seen",
            MemoKind::AgentLessonsClient => "agent_lessons_client",
            MemoKind::AgentLessonsProxy => "agent_lessons_proxy",
            MemoKind::Wake => "wake",
            MemoKind::FilterReplay => "filter_replay",
            MemoKind::ClientTake => "client_take",
            MemoKind::LessonDecided => "lesson_decided",
            MemoKind::SideCallBackoff => "side_call_backoff",
            MemoKind::SupplyHold => "supply_hold",
            MemoKind::CodexContext => "codex_context",
            MemoKind::LessonAssignment => "lesson_assignment",
        }
    }

    pub fn parse(name: &str) -> Option<MemoKind> {
        MemoKind::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    pub fn boot_complete(self) -> bool {
        matches!(self, MemoKind::ClientTake)
    }

    pub fn worker_kind(self) -> bool {
        matches!(self, MemoKind::SteerDebounce | MemoKind::VerdictDeferred)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LinkRow {
    pub failures: i32,
    pub failing_since: Option<DateTime<Utc>>,
    pub announced: bool,
    pub open_until: Option<DateTime<Utc>>,
    pub cooldown_ms: Option<i64>,
    pub hold_until: Option<DateTime<Utc>>,
    pub hold_wait_ms: Option<i64>,
    pub timeout_streak: i32,
    pub recent_calls: Vec<DateTime<Utc>>,
    pub last_failure: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowRow {
    pub used: i32,
    pub window_start: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RowKey {
    LlmLink {
        link: String,
    },
    LimiterWindow {
        limiter: String,
        window: String,
        role: String,
    },
    SessionMemo {
        session: Uuid,
        kind: MemoKind,
        subkey: String,
    },
    WorkerMemo {
        worker: String,
        key: String,
    },
    Worker {
        worker: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    LlmLinks,
    LimiterWindows,
    SessionMemos,
    WorkerMemos,
    Workers,
}

impl Table {
    pub fn name(self) -> &'static str {
        match self {
            Table::LlmLinks => "state.llm_links",
            Table::LimiterWindows => "state.llm_limiter_windows",
            Table::SessionMemos => "state.session_memos",
            Table::WorkerMemos => "state.worker_memos",
            Table::Workers => "state.workers",
        }
    }
}

impl RowKey {
    pub fn table(&self) -> Table {
        match self {
            RowKey::LlmLink { .. } => Table::LlmLinks,
            RowKey::LimiterWindow { .. } => Table::LimiterWindows,
            RowKey::SessionMemo { .. } => Table::SessionMemos,
            RowKey::WorkerMemo { .. } => Table::WorkerMemos,
            RowKey::Worker { .. } => Table::Workers,
        }
    }

    pub fn session(&self) -> Option<Uuid> {
        match self {
            RowKey::SessionMemo { session, .. } => Some(*session),
            _ => None,
        }
    }

    pub fn retry_when_refused(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RowValue {
    Link(LinkRow),
    Window(WindowRow),
    Json {
        value: serde_json::Value,
        expires_at: Option<DateTime<Utc>>,
    },
    Delete,
}
