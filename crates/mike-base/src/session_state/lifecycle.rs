use chrono::{DateTime, Duration, Utc};

pub const ACTIVE_WINDOW_MINUTES: i64 = 15;
pub const LAPSED_AFTER_HOURS: i64 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    Active,
    Open,
    Idle,
    Ended,
}

impl Lifecycle {
    pub fn as_str(self) -> &'static str {
        match self {
            Lifecycle::Active => "active",
            Lifecycle::Open => "open",
            Lifecycle::Idle => "idle",
            Lifecycle::Ended => "ended",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "active" => Some(Lifecycle::Active),
            "open" => Some(Lifecycle::Open),
            "idle" => Some(Lifecycle::Idle),
            "ended" => Some(Lifecycle::Ended),
            _ => None,
        }
    }

    pub fn is_live(self) -> bool {
        matches!(self, Lifecycle::Active | Lifecycle::Open)
    }

    pub fn of(facts: &LifecycleFacts, now: DateTime<Utc>) -> Self {
        if facts.effective_end().is_some() {
            return Lifecycle::Ended;
        }
        let window = now - Duration::minutes(ACTIVE_WINDOW_MINUTES);
        if facts.last_seen.is_some_and(|seen| seen > window) {
            return Lifecycle::Active;
        }
        let presence = latest(facts.last_heartbeat_at, facts.lease_renewed_at);
        if presence.is_some_and(|at| at > window) {
            return Lifecycle::Open;
        }
        Lifecycle::Idle
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    Released,
    ReapedDeadPid,
    LeaseLapsed,
    Lapsed,
    Killed,
    LaunchClosed,
    BudgetReleased,
    RuntimeEnded,
}

impl EndReason {
    pub const ALL: [EndReason; 8] = [
        EndReason::Released,
        EndReason::ReapedDeadPid,
        EndReason::LeaseLapsed,
        EndReason::Lapsed,
        EndReason::Killed,
        EndReason::LaunchClosed,
        EndReason::BudgetReleased,
        EndReason::RuntimeEnded,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            EndReason::Released => "released",
            EndReason::ReapedDeadPid => "reaped_dead_pid",
            EndReason::LeaseLapsed => "lease_lapsed",
            EndReason::Lapsed => "lapsed",
            EndReason::Killed => "killed",
            EndReason::LaunchClosed => "launch_closed",
            EndReason::BudgetReleased => "budget_released",
            EndReason::RuntimeEnded => "runtime_ended",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LifecycleFacts {
    pub last_seen: Option<DateTime<Utc>>,
    pub last_heartbeat_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub lease_renewed_at: Option<DateTime<Utc>>,
    pub released_at: Option<DateTime<Utc>>,
}

impl LifecycleFacts {
    pub fn last_active(&self) -> Option<DateTime<Utc>> {
        latest(
            latest(self.last_seen, self.last_heartbeat_at),
            self.lease_renewed_at,
        )
    }

    pub fn end_at(&self) -> Option<DateTime<Utc>> {
        latest(self.ended_at, self.released_at)
    }

    pub fn effective_end(&self) -> Option<DateTime<Utc>> {
        let end = self.end_at()?;
        match self.last_active() {
            Some(active) if active > end => None,
            _ => Some(end),
        }
    }
}

fn latest(a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>) -> Option<DateTime<Utc>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
pub(crate) mod tests;
