use std::time::Instant;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::link_state;
use crate::circuit_breaker::CircuitBreaker;

pub struct SavedBreaker {
    key: String,
    breaker: CircuitBreaker,
    seen: Option<u64>,
    last_failure: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pause {
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

impl SavedBreaker {
    pub fn new(key: String, breaker: CircuitBreaker) -> Self {
        let mut saved = Self {
            key,
            breaker,
            seen: None,
            last_failure: None,
        };
        saved.sync();
        saved
    }

    pub fn fresh(key: String, breaker: CircuitBreaker) -> Self {
        link_state::clear(&key);
        Self::new(key, breaker)
    }

    fn sync(&mut self) {
        let epoch = link_state::restored_epoch();
        if self.seen == Some(epoch) {
            return;
        }
        self.seen = Some(epoch);
        if let Some(row) = link_state::get(&self.key) {
            self.breaker.restore(link_state::breaker_state(&row));
            self.last_failure = row.last_failure;
        }
    }

    fn save(&self) {
        let mut row = link_state::breaker_row(&self.key, self.breaker.snapshot());
        if row.failures > 0 || row.open_until.is_some() {
            row.last_failure.clone_from(&self.last_failure);
        }
        link_state::save(&self.key, row);
    }

    pub fn note_error(&mut self, error: &str) {
        self.sync();
        self.last_failure = Some(json!({ "message": error }));
    }

    pub fn pause(&mut self, now: Instant) -> Option<Pause> {
        if !self.should_skip(now) {
            return None;
        }
        let until = self.breaker.snapshot().open_until.map(link_state::wall);
        let last_error = self
            .last_failure
            .as_ref()
            .and_then(|failure| failure["message"].as_str())
            .map(str::to_owned);
        Some(Pause {
            since: link_state::get(&self.key).and_then(|row| row.failing_since),
            until,
            last_error,
        })
    }

    pub fn should_skip(&mut self, now: Instant) -> bool {
        self.sync();
        self.breaker.should_skip(now)
    }

    pub fn record(&mut self, succeeded: bool, now: Instant) {
        self.sync();
        self.breaker.record(succeeded, now);
        if succeeded {
            self.last_failure = None;
        }
        self.save();
    }

    pub fn trip(&mut self, now: Instant) {
        self.sync();
        self.breaker.trip(now);
        self.save();
    }

    pub fn trip_for_max_cooldown(&mut self, now: Instant) {
        self.sync();
        self.breaker.trip_for_max_cooldown(now);
        self.save();
    }
}
