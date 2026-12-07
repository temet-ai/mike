use std::time::Instant;

use super::link_state;
use crate::circuit_breaker::CircuitBreaker;

pub struct SavedBreaker {
    key: String,
    breaker: CircuitBreaker,
    seen: Option<u64>,
}

impl SavedBreaker {
    pub fn new(key: String, breaker: CircuitBreaker) -> Self {
        let mut saved = Self {
            key,
            breaker,
            seen: None,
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
        }
    }

    fn save(&self) {
        let row = link_state::breaker_row(&self.key, self.breaker.snapshot());
        link_state::save(&self.key, row);
    }

    pub fn should_skip(&mut self, now: Instant) -> bool {
        self.sync();
        self.breaker.should_skip(now)
    }

    pub fn record(&mut self, succeeded: bool, now: Instant) {
        self.sync();
        self.breaker.record(succeeded, now);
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
