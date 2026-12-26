use std::time::Instant;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::{BREAKER_BASE_COOLDOWN, BREAKER_MAX_COOLDOWN, BREAKER_THRESHOLD, COLD_AFTER_SECS};
use crate::circuit_breaker::CircuitBreaker;
use crate::llm::link_state::RERANK;
use crate::llm::saved_breaker::SavedBreaker;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Ok,
    Loading,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RerankPhase {
    Off,
    Idle,
    Ready,
    Loading,
    Unavailable,
}

#[derive(Debug, Clone, Serialize)]
pub struct RerankStatus {
    pub phase: RerankPhase,
    pub url: String,
    pub model: String,
    pub breaker_open: bool,
    pub last_ok_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub failing_since: Option<DateTime<Utc>>,
}

pub struct Runtime {
    breaker: SavedBreaker,
    last: Option<Outcome>,
    last_ok_at: Option<DateTime<Utc>>,
    last_error: Option<(DateTime<Utc>, String)>,
    failing_since: Option<DateTime<Utc>>,
}

impl Runtime {
    pub fn new() -> Self {
        Self::with_breaker(SavedBreaker::new(RERANK.to_owned(), breaker()))
    }

    pub fn fresh() -> Self {
        Self::with_breaker(SavedBreaker::fresh(RERANK.to_owned(), breaker()))
    }

    fn with_breaker(breaker: SavedBreaker) -> Self {
        Self {
            breaker,
            last: None,
            last_ok_at: None,
            last_error: None,
            failing_since: None,
        }
    }

    pub fn breaker_open(&mut self, now: Instant) -> bool {
        self.breaker.should_skip(now)
    }

    pub fn expects_cold_start(&self) -> bool {
        self.expects_cold_start_at(Utc::now())
    }

    pub fn expects_cold_start_at(&self, now: DateTime<Utc>) -> bool {
        match self.last {
            None | Some(Outcome::Loading) => true,
            Some(Outcome::Failed) => false,
            Some(Outcome::Ok) => self
                .last_ok_at
                .is_none_or(|at| now - at > chrono::Duration::seconds(COLD_AFTER_SECS)),
        }
    }

    pub fn record_ok(&mut self) {
        self.breaker.record(true, Instant::now());
        self.last = Some(Outcome::Ok);
        self.last_ok_at = Some(Utc::now());
        self.last_error = None;
        self.failing_since = None;
    }

    pub fn record_loading(&mut self) {
        self.last = Some(Outcome::Loading);
    }

    pub fn record_failure(&mut self, message: String) {
        self.breaker.record(false, Instant::now());
        self.last = Some(Outcome::Failed);
        let now = Utc::now();
        self.last_error = Some((now, message));
        self.failing_since.get_or_insert(now);
    }

    pub fn status(&mut self, enabled: bool, url: String, model: String) -> RerankStatus {
        let breaker_open = self.breaker_open(Instant::now());
        let phase = if !enabled {
            RerankPhase::Off
        } else if breaker_open {
            RerankPhase::Unavailable
        } else {
            match self.last {
                None => RerankPhase::Idle,
                Some(Outcome::Ok) => RerankPhase::Ready,
                Some(Outcome::Loading) => RerankPhase::Loading,
                Some(Outcome::Failed) => RerankPhase::Unavailable,
            }
        };
        RerankStatus {
            phase,
            url,
            model,
            breaker_open,
            last_ok_at: self.last_ok_at,
            last_error: self.last_error.as_ref().map(|(_, m)| m.clone()),
            last_error_at: self.last_error.as_ref().map(|(at, _)| *at),
            failing_since: self.failing_since,
        }
    }
}

fn breaker() -> CircuitBreaker {
    CircuitBreaker::new(
        BREAKER_THRESHOLD,
        BREAKER_BASE_COOLDOWN,
        BREAKER_MAX_COOLDOWN,
    )
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}
