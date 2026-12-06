use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use super::worker::{floors_due, older_than};

pub const FLOOR_BACKSTOP: Duration = Duration::from_secs(24 * 3_600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorAnswer {
    Known(bool),
    Read,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    embedder_key: String,
    has_floors: bool,
    last_computed: Option<DateTime<Utc>>,
    read_at: Instant,
}

impl Seen {
    fn fresh_for(&self, embedder_key: &str, now: Instant) -> bool {
        self.embedder_key == embedder_key && now < self.read_at + FLOOR_BACKSTOP
    }
}

#[derive(Debug, Default)]
pub struct FloorWatch {
    seen: Option<Seen>,
}

impl FloorWatch {
    pub fn answer(
        &self,
        embedder_key: &str,
        last_attempt: Option<DateTime<Utc>>,
        now: Instant,
    ) -> FloorAnswer {
        if !older_than(last_attempt, 24) {
            return FloorAnswer::Known(false);
        }
        match &self.seen {
            Some(seen) if seen.fresh_for(embedder_key, now) => FloorAnswer::Known(floors_due(
                seen.has_floors,
                seen.last_computed,
                last_attempt,
            )),
            _ => FloorAnswer::Read,
        }
    }

    pub fn remember(
        &mut self,
        embedder_key: &str,
        has_floors: bool,
        last_computed: Option<DateTime<Utc>>,
        now: Instant,
    ) {
        self.seen = Some(Seen {
            embedder_key: embedder_key.to_owned(),
            has_floors,
            last_computed,
            read_at: now,
        });
    }

    pub fn forget(&mut self) {
        self.seen = None;
    }
}

#[cfg(test)]
#[path = "tests/floor_watch_tests.rs"]
mod tests;
