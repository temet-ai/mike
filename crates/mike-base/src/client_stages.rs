use std::collections::BTreeSet;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use dashmap::DashMap;
use uuid::Uuid;

use crate::base_state::BaseState;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SELF_IDENTITY: &str = "self_identity";
pub const WORKSPACE_BRIEFING: &str = "workspace_briefing";
pub const CHANGE_RECORD_TAIL: &str = "change_record_tail";
pub const REMINDERS: &str = "reminders";
pub const GIT_READ_HINT: &str = "git_read_hint";
pub const MEMORY_KEEPER: &str = "memory_keeper";
pub const RECALL: &str = "recall";
pub const WEASEL_GUARD: &str = "weasel_guard";

pub const STAGES: [&str; 8] = [
    SELF_IDENTITY,
    WORKSPACE_BRIEFING,
    CHANGE_RECORD_TAIL,
    REMINDERS,
    GIT_READ_HINT,
    MEMORY_KEEPER,
    RECALL,
    WEASEL_GUARD,
];

const MAX_SESSIONS: usize = 16_384;
pub const KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

struct Declared {
    stages: BTreeSet<&'static str>,
    at: Instant,
}

static DECLARED: LazyLock<DashMap<String, Declared>> = LazyLock::new(DashMap::new);

pub fn stage(name: &str) -> Option<&'static str> {
    STAGES.iter().copied().find(|known| *known == name)
}

pub fn toggle_key(stage: &str) -> Option<&'static str> {
    Some(match stage {
        SELF_IDENTITY => "client_serves_self_identity",
        WORKSPACE_BRIEFING => "client_serves_workspace_briefing",
        CHANGE_RECORD_TAIL => "client_serves_change_record_tail",
        REMINDERS => "client_serves_reminders",
        GIT_READ_HINT => "client_serves_git_read_hint",
        MEMORY_KEEPER => "client_serves_memory_keeper",
        RECALL => "client_serves_recall",
        WEASEL_GUARD => "client_serves_weasel_guard",
        _ => return None,
    })
}

pub fn left_to_client(state: &BaseState, session: &str, stage: &str) -> bool {
    serves(session, stage) && toggle_on(state, stage)
}

pub fn serves(session: &str, stage: &str) -> bool {
    DECLARED
        .get(session)
        .is_some_and(|declared| declared.stages.contains(stage))
}

pub fn declare(session: &str, stages: &[&'static str]) -> Vec<&'static str> {
    declare_at(session, stages, Instant::now())
}

fn declare_at(session: &str, stages: &[&'static str], now: Instant) -> Vec<&'static str> {
    if stages.is_empty() {
        return Vec::new();
    }
    if DECLARED.len() >= MAX_SESSIONS && !DECLARED.contains_key(session) {
        DECLARED.retain(|_, declared| now.saturating_duration_since(declared.at) < KEPT_FOR);
    }
    let mut held = DECLARED
        .entry(session.to_owned())
        .or_insert_with(|| Declared {
            stages: BTreeSet::new(),
            at: now,
        });
    held.at = held.at.max(now);
    stages
        .iter()
        .copied()
        .filter(|stage| held.stages.insert(stage))
        .collect()
}

pub fn declare_from_client<'a>(
    state: &BaseState,
    session: &str,
    names: impl IntoIterator<Item = &'a str>,
) -> Vec<&'static str> {
    let stages: Vec<&'static str> = names
        .into_iter()
        .filter_map(stage)
        .filter(|stage| toggle_on(state, stage))
        .collect();
    let added = declare(session, &stages);
    keep(state.persist(), session, &added);
    added
}

fn toggle_on(state: &BaseState, stage: &str) -> bool {
    toggle_key(stage).is_some_and(|key| crate::web_base::client_serves::client_serves(state, key))
}

fn keep(persist: Option<&PersistHandle>, session: &str, added: &[&'static str]) {
    let (Some(persist), Ok(session_uuid), false) =
        (persist, session.parse::<Uuid>(), added.is_empty())
    else {
        return;
    };
    let (persist, added) = (persist.clone(), added.to_vec());
    tokio::spawn(async move {
        if let Err(error) = persist.record_client_stages(session_uuid, &added).await {
            tracing::warn!(session_id = %session_uuid, %error, "client stages: write failed");
        }
    });
}

pub fn restore(rows: Vec<(Uuid, Vec<String>)>) -> usize {
    let mut restored = 0;
    for (session, names) in rows {
        let stages: Vec<&'static str> = names.iter().filter_map(|name| stage(name)).collect();
        restored += usize::from(!declare(&session.to_string(), &stages).is_empty());
    }
    restored
}

pub async fn reload(persist: &PersistHandle, since: DateTime<Utc>) -> Result<usize, PersistError> {
    Ok(restore(persist.recent_client_stages(since).await?))
}

#[cfg(any(test, feature = "test-seams"))]
pub fn forget(session: &str) {
    DECLARED.remove(session);
}

#[cfg(test)]
#[path = "client_stages_tests.rs"]
mod tests;
