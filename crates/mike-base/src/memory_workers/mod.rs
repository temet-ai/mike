use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use crate::worker_state::{Refusal, Skip as Recorded};

#[cfg(test)]
mod tests;

pub const SUPPLY_VERDICT: &str = "supply_verdict";
pub const RERANK_NIGHTLY: &str = "rerank_nightly";
pub const LESSON_PROPOSER: &str = "lesson_proposer";

pub const CATCH_UP_AFTER_HOURS: i64 = 24;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    Off,
    OutsideWindow,
    Busy,
    Worker(Refusal),
    NoClient,
}

impl Skip {
    pub fn recorded(self) -> Refusal {
        match self {
            Skip::Off => Recorded::ToggleOff.into(),
            Skip::OutsideWindow => Recorded::QuietWindow.into(),
            Skip::Busy => Recorded::Idle.into(),
            Skip::Worker(reason) => reason,
            Skip::NoClient => Recorded::NoClient.into(),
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
