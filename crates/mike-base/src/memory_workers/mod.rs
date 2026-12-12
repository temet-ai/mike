use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

#[cfg(test)]
mod tests;

pub const SUPPLY_VERDICT: &str = "supply_verdict";
pub const RERANK_NIGHTLY: &str = "rerank_nightly";
pub const LESSON_PROPOSER: &str = "lesson_proposer";

pub const CATCH_UP_AFTER_HOURS: i64 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    Off,
    OutsideWindow,
    Busy,
    NotLeader,
    Worker(crate::worker_state::Skip),
    NoClient,
}

impl Skip {
    pub fn recorded(self) -> crate::worker_state::Skip {
        match self {
            Skip::Off => crate::worker_state::Skip::ToggleOff,
            Skip::OutsideWindow => crate::worker_state::Skip::QuietWindow,
            Skip::Busy => crate::worker_state::Skip::Idle,
            Skip::Worker(reason) => reason,
            Skip::NotLeader => crate::worker_state::Skip::LeaseHeldElsewhere,
            Skip::NoClient => crate::worker_state::Skip::NoClient,
        }
    }
}

pub fn catch_up_due(last_finished: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    last_finished.is_none_or(|at| now - at >= Duration::hours(CATCH_UP_AFTER_HOURS))
}

pub fn gate(
    in_window: bool,
    last_finished: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    idle: bool,
) -> Option<Skip> {
    if !in_window && !catch_up_due(last_finished, now) {
        return Some(Skip::OutsideWindow);
    }
    (!idle).then_some(Skip::Busy)
}
