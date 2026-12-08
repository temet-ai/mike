use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::web_base::capability::CapabilityState;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fact {
    pub id: &'static str,
    pub label: &'static str,
    pub state: CapabilityState,
    pub affects_sessions: bool,
    pub known: bool,
    pub detail: String,
    pub fix: String,
    pub observed_at: DateTime<Utc>,
}

impl Fact {
    pub fn counts(&self) -> bool {
        self.affects_sessions
            && matches!(
                self.state,
                CapabilityState::Degraded | CapabilityState::Inert
            )
    }

    pub fn is_problem(&self) -> bool {
        matches!(
            self.state,
            CapabilityState::Degraded | CapabilityState::Inert
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Local {
    pub facts: BTreeMap<&'static str, Fact>,
}

impl Local {
    pub fn fact(&self, id: &str) -> Option<&Fact> {
        self.facts.get(id)
    }
}

static LOCAL: LazyLock<ArcSwap<Local>> = LazyLock::new(|| ArcSwap::from_pointee(Local::default()));

pub fn note(fact: Fact) {
    LOCAL.rcu(|current| {
        let mut next = (**current).clone();
        let newer = next
            .facts
            .get(fact.id)
            .is_none_or(|held| held.observed_at <= fact.observed_at);
        if newer {
            next.facts.insert(fact.id, fact.clone());
        }
        Arc::new(next)
    });
}

pub fn snapshot() -> Arc<Local> {
    LOCAL.load_full()
}

#[cfg(any(test, feature = "test-seams"))]
pub fn clear_for_tests() {
    LOCAL.store(Arc::new(Local::default()));
}
