use std::sync::LazyLock;

use dashmap::DashMap;

const MAX_BOUND: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestRef {
    InFlight(u64),
    Captured(u64),
}

impl RequestRef {
    pub const UNROOTED: RequestRef = RequestRef::Captured(0);

    pub fn captured(self) -> Option<u64> {
        match self {
            RequestRef::Captured(id) => Some(id),
            RequestRef::InFlight(id) => BOUND.get(&id).map(|captured| *captured),
        }
    }

    pub(super) fn settled(self, in_flight: u64, captured: u64) -> Self {
        match self {
            RequestRef::InFlight(id) if id == in_flight => RequestRef::Captured(captured),
            other => other.captured().map_or(other, RequestRef::Captured),
        }
    }

    pub(super) fn not_older_than(self, stored: u64) -> bool {
        match self {
            RequestRef::InFlight(_) => true,
            RequestRef::Captured(id) => id >= stored,
        }
    }
}

static BOUND: LazyLock<DashMap<u64, u64>> = LazyLock::new(DashMap::new);

pub(super) fn remember(in_flight: u64, captured: u64) {
    if BOUND.len() >= MAX_BOUND {
        BOUND.clear();
    }
    BOUND.insert(in_flight, captured);
}
