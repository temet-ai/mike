use std::sync::LazyLock;
use std::time::{Duration, Instant};

use dashmap::DashMap;

const MAX_BOUND: usize = 4_096;
const BOUND_FOR: Duration = Duration::from_secs(10 * 60);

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
            RequestRef::InFlight(id) => BOUND.get(&id).map(|bound| bound.0),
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

static BOUND: LazyLock<DashMap<u64, (u64, Instant)>> = LazyLock::new(DashMap::new);

pub(super) fn remember(in_flight: u64, captured: u64) {
    remember_at(in_flight, captured, Instant::now());
}

fn remember_at(in_flight: u64, captured: u64, now: Instant) {
    if BOUND.len() >= MAX_BOUND {
        BOUND.retain(|_, (_, at)| now.saturating_duration_since(*at) < BOUND_FOR);
    }
    BOUND.insert(in_flight, (captured, now));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_keeps_in_flight_mapping_at_cap() {
        let start = Instant::now();
        for id in 0..MAX_BOUND as u64 {
            remember_at(id, id + 1_000_000, start);
        }
        remember_at(9_000_000, 9_000_001, start + Duration::from_secs(60));
        assert_eq!(RequestRef::InFlight(0).captured(), Some(1_000_000));
        assert_eq!(RequestRef::InFlight(9_000_000).captured(), Some(9_000_001));
        let later = start + BOUND_FOR + Duration::from_secs(1);
        remember_at(9_000_002, 9_000_003, later);
        assert_eq!(RequestRef::InFlight(0).captured(), None);
        assert_eq!(RequestRef::InFlight(9_000_000).captured(), Some(9_000_001));
        assert_eq!(RequestRef::InFlight(9_000_002).captured(), Some(9_000_003));
    }
}
