use std::collections::{BTreeMap, BTreeSet};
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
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
    pub accounted_links: BTreeMap<&'static str, BTreeSet<String>>,
}

impl Local {
    pub fn fact(&self, id: &str) -> Option<&Fact> {
        self.facts.get(id)
    }

    pub fn accounts_for(&self, link: &str) -> bool {
        self.accounted_links
            .values()
            .any(|links| links.contains(link))
    }

    pub fn note(&mut self, fact: Fact, links: BTreeSet<String>) {
        let newer = self
            .facts
            .get(fact.id)
            .is_none_or(|held| held.observed_at <= fact.observed_at);
        if !newer {
            return;
        }
        self.accounted_links.remove(fact.id);
        if !links.is_empty() {
            self.accounted_links.insert(fact.id, links);
        }
        self.facts.insert(fact.id, fact);
    }
}

static LOCAL: LazyLock<ArcSwap<Local>> = LazyLock::new(|| ArcSwap::from_pointee(Local::default()));

pub fn note(fact: Fact) {
    note_with_links(fact, BTreeSet::new());
}

pub fn note_with_links(fact: Fact, links: BTreeSet<String>) {
    LOCAL.rcu(|current| {
        let mut next = (**current).clone();
        next.note(fact.clone(), links.clone());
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
