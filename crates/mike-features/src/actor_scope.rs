use chrono::{DateTime, Utc};

use crate::session_state::SessionKind;
use crate::session_state::actors::Policy;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorScope {
    pub kinds: Vec<String>,
    pub active_since: Option<DateTime<Utc>>,
}

impl ActorScope {
    pub fn of(policy: &Policy, now: DateTime<Utc>) -> Self {
        Self {
            kinds: codes(policy.kinds),
            active_since: policy
                .window
                .and_then(|window| chrono::Duration::from_std(window).ok())
                .map(|window| now - window),
        }
    }

    pub fn every_session() -> Self {
        Self {
            kinds: codes(&SessionKind::ALL),
            active_since: None,
        }
    }
}

fn codes(kinds: &[SessionKind]) -> Vec<String> {
    kinds.iter().map(|kind| kind.as_str().to_owned()).collect()
}

#[cfg(test)]
#[path = "actor_scope_tests.rs"]
mod actor_scope_tests;
