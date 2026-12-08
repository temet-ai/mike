use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::cache::{MikeState, cache, poke};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::dependencies::DependencyRow;

pub const DEPENDENCY: &str = "openrouter_credit";
pub const OUT_OF_CREDIT_HOLDS: TimeDelta = TimeDelta::minutes(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Credit {
    Answering,
    OutOfCredit,
}

impl Credit {
    pub fn as_str(self) -> &'static str {
        match self {
            Credit::Answering => "answering",
            Credit::OutOfCredit => "out_of_credit",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "answering" => Some(Credit::Answering),
            "out_of_credit" => Some(Credit::OutOfCredit),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observation {
    pub credit: Credit,
    pub at: DateTime<Utc>,
}

pub fn credit_scope(key: &str) -> String {
    let digest = Sha256::digest(key.as_bytes());
    hex::encode(digest).chars().take(16).collect()
}

static SEEN: LazyLock<Mutex<HashMap<String, Observation>>> = LazyLock::new(Mutex::default);
static SINK: OnceLock<(PersistHandle, Uuid)> = OnceLock::new();

pub fn install_sink(persist: &PersistHandle) {
    if let Some(machine) = persist.host_machine() {
        let _already = SINK.set((persist.clone(), machine));
    }
}

pub fn observe(scope: &str, credit: Credit) {
    observe_at(scope, credit, Utc::now());
}

pub fn observe_at(scope: &str, credit: Credit, at: DateTime<Utc>) {
    let changed = {
        let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        let before = seen.get(scope).copied();
        if before.is_some_and(|held| held.at > at) {
            return;
        }
        seen.insert(scope.to_owned(), Observation { credit, at });
        before.is_none_or(|held| held.credit != credit)
    };
    if changed || credit == Credit::OutOfCredit || clears_shared(scope, credit, at) {
        write(scope, credit, at);
    }
}

static CLEARED: LazyLock<Mutex<HashMap<String, DateTime<Utc>>>> = LazyLock::new(Mutex::default);

fn clears_shared(scope: &str, credit: Credit, at: DateTime<Utc>) -> bool {
    if credit != Credit::Answering {
        return false;
    }
    let Some(theirs) = shared(&cache().current(), scope) else {
        return false;
    };
    if theirs.credit != Credit::OutOfCredit || theirs.at >= at {
        return false;
    }
    let mut cleared = CLEARED.lock().unwrap_or_else(PoisonError::into_inner);
    if cleared.get(scope).is_some_and(|done| *done >= theirs.at) {
        return false;
    }
    cleared.insert(scope.to_owned(), theirs.at);
    true
}

fn write(scope: &str, credit: Credit, at: DateTime<Utc>) {
    let Some((persist, machine)) = SINK.get().cloned() else {
        return;
    };
    let row = DependencyRow {
        dependency: DEPENDENCY.to_owned(),
        scope: scope.to_owned(),
        condition: credit.as_str().to_owned(),
        since: at,
        detail: json!({}),
        affects_sessions: true,
        checked_at: at,
    };
    if tokio::runtime::Handle::try_current().is_err() {
        return;
    }
    tokio::spawn(async move {
        match persist.upsert_dependency(machine, &row).await {
            Ok(()) => poke(),
            Err(error) => tracing::warn!(%error, "OpenRouter credit fact not saved"),
        }
    });
}

pub fn local_scopes() -> Vec<String> {
    SEEN.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .keys()
        .cloned()
        .collect()
}

pub fn local(scope: &str) -> Option<Observation> {
    SEEN.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(scope)
        .copied()
}

pub fn shared(state: &MikeState, scope: &str) -> Option<Observation> {
    state
        .machines
        .iter()
        .filter_map(|machine| machine.dependencies.as_array())
        .flatten()
        .filter(|row| row["dependency"] == DEPENDENCY && row["scope"] == scope)
        .filter_map(|row| {
            let credit = Credit::parse(row["condition"].as_str()?)?;
            let at = row["checked_at"].as_str()?.parse().ok()?;
            Some(Observation { credit, at })
        })
        .max_by_key(|observation| observation.at)
}

pub fn newest(state: &MikeState, scope: &str) -> Option<Observation> {
    match (local(scope), shared(state, scope)) {
        (Some(mine), Some(theirs)) => Some(if theirs.at > mine.at { theirs } else { mine }),
        (mine, theirs) => mine.or(theirs),
    }
}

pub fn effective(observation: Option<Observation>, now: DateTime<Utc>) -> Option<Credit> {
    let observation = observation?;
    match observation.credit {
        Credit::OutOfCredit if now - observation.at >= OUT_OF_CREDIT_HOLDS => None,
        credit => Some(credit),
    }
}

pub fn admits(scope: &str) -> bool {
    let state = cache().current();
    effective(newest(&state, scope), Utc::now()) != Some(Credit::OutOfCredit)
}

#[cfg(any(test, feature = "test-seams"))]
pub fn forget_for_tests() {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner).clear();
    CLEARED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

#[cfg(test)]
#[path = "credit_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "credit_db_tests.rs"]
mod db_tests;

#[cfg(test)]
#[path = "credit_clear_db_tests.rs"]
mod clear_db_tests;
