use std::time::Duration;

use super::probe::{self, Bounded, ProbeState};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::pool_classes::PoolClass;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CapturePing {
    Answered,
    Slow(String),
    Unreachable(String),
    Rejected(String),
}

impl CapturePing {
    pub fn probe_state(&self) -> ProbeState {
        match self {
            CapturePing::Answered => ProbeState::Ok,
            CapturePing::Slow(_) => ProbeState::TimedOut,
            CapturePing::Unreachable(_) | CapturePing::Rejected(_) => ProbeState::Failed,
        }
    }
}

pub async fn ping(persist: &PersistHandle, limit: Duration) -> CapturePing {
    let capture = persist.capture();
    match probe::within(capture.ping(), limit).await {
        Bounded::Done(Ok(())) => CapturePing::Answered,
        Bounded::Done(Err(error)) => from_error(&error, capture.pool().options().get_acquire_timeout()),
        Bounded::TimedOut => slow(limit),
    }
}

pub fn from_error(error: &sqlx::Error, pool_acquire_timeout: Duration) -> CapturePing {
    match error {
        sqlx::Error::PoolTimedOut => slow(pool_acquire_timeout),
        sqlx::Error::Io(_) | sqlx::Error::Tls(_) | sqlx::Error::PoolClosed => {
            CapturePing::Unreachable(format!("the database does not answer ({error})"))
        }
        other => CapturePing::Rejected(format!(
            "the database rejects the {} pool's connection ({other})",
            PoolClass::Capture.label()
        )),
    }
}

fn slow(waited: Duration) -> CapturePing {
    CapturePing::Slow(format!(
        "the database is slow (acquire timed out after {} on the {} pool)",
        spoken(waited),
        PoolClass::Capture.label()
    ))
}

fn spoken(waited: Duration) -> String {
    let millis = waited.as_millis();
    if millis % 1000 == 0 {
        format!("{} s", millis / 1000)
    } else {
        format!("{millis} ms")
    }
}

#[cfg(test)]
#[path = "capture_ping_tests.rs"]
mod capture_ping_tests;
