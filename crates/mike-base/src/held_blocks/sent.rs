use std::collections::HashSet;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use dashmap::DashMap;

use super::scan::{self, BlockKey};

const MAX_SESSIONS: usize = 16_384;

struct Pending {
    keys: HashSet<BlockKey>,
    noted: u64,
}

static SENT: LazyLock<DashMap<String, Pending>> = LazyLock::new(DashMap::new);
static NOTED: AtomicU64 = AtomicU64::new(0);

fn next_noted() -> u64 {
    NOTED.fetch_add(1, Ordering::Relaxed)
}

fn make_room(session: &str) {
    if SENT.len() < MAX_SESSIONS || SENT.contains_key(session) {
        return;
    }
    let oldest = SENT
        .iter()
        .min_by_key(|entry| entry.value().noted)
        .map(|entry| entry.key().clone());
    if let Some(oldest) = oldest {
        SENT.remove(&oldest);
    }
}

pub fn note_sent(session: &str, text: &str) {
    let keys = scan::blocks_in(text);
    if keys.is_empty() {
        return;
    }
    make_room(session);
    let mut pending = SENT.entry(session.to_owned()).or_insert_with(|| Pending {
        keys: HashSet::new(),
        noted: 0,
    });
    pending.noted = next_noted();
    pending.keys.extend(keys);
}

pub(super) fn replace(session: &str, keys: Vec<BlockKey>) {
    if keys.is_empty() {
        SENT.remove(session);
        return;
    }
    make_room(session);
    SENT.insert(
        session.to_owned(),
        Pending {
            keys: keys.into_iter().collect(),
            noted: next_noted(),
        },
    );
}

pub(super) fn remove(session: &str, keys: &[BlockKey]) {
    if let Some(mut pending) = SENT.get_mut(session) {
        pending.keys.retain(|key| !keys.contains(key));
    }
}

pub(super) fn clear(session: &str) {
    SENT.remove(session);
}

pub(super) fn contains(session: &str, key: &BlockKey) -> bool {
    SENT.get(session)
        .is_some_and(|pending| pending.keys.contains(key))
}

pub(super) fn has_source(session: &str, source: &str) -> bool {
    SENT.get(session)
        .is_some_and(|pending| pending.keys.iter().any(|key| key.source == source))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROSTER: &str =
        "<system-reminder source=\"proxy-workspace-briefing\">\nroster\n</system-reminder>";

    #[test]
    fn sent_keeps_recent_sessions_at_cap() {
        let sessions: Vec<String> = (0..MAX_SESSIONS).map(|i| format!("sent-{i}")).collect();
        for session in &sessions {
            note_sent(session, ROSTER);
        }
        note_sent(&sessions[0], ROSTER);
        note_sent("sent-newcomer", ROSTER);
        let source = "proxy-workspace-briefing";
        assert!(has_source("sent-newcomer", source));
        assert!(has_source(&sessions[0], source));
        assert!(!has_source(&sessions[1], source));
        assert!(has_source(&sessions[2], source));
        assert_eq!(SENT.len(), MAX_SESSIONS);
    }
}
