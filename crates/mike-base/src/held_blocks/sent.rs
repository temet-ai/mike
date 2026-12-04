use std::collections::HashSet;
use std::sync::LazyLock;

use dashmap::DashMap;

use super::scan::{self, BlockKey};

const MAX_SESSIONS: usize = 16_384;

static SENT: LazyLock<DashMap<String, HashSet<BlockKey>>> = LazyLock::new(DashMap::new);

pub fn note_sent(session: &str, text: &str) {
    let keys = scan::blocks_in(text);
    if keys.is_empty() {
        return;
    }
    if SENT.len() >= MAX_SESSIONS && !SENT.contains_key(session) {
        SENT.clear();
    }
    SENT.entry(session.to_owned()).or_default().extend(keys);
}

pub(super) fn replace(session: &str, keys: Vec<BlockKey>) {
    if keys.is_empty() {
        SENT.remove(session);
        return;
    }
    if SENT.len() >= MAX_SESSIONS && !SENT.contains_key(session) {
        SENT.clear();
    }
    SENT.insert(session.to_owned(), keys.into_iter().collect());
}

pub(super) fn clear(session: &str) {
    SENT.remove(session);
}

pub(super) fn contains(session: &str, key: &BlockKey) -> bool {
    SENT.get(session)
        .is_some_and(|pending| pending.contains(key))
}

pub(super) fn has_source(session: &str, source: &str) -> bool {
    SENT.get(session)
        .is_some_and(|pending| pending.iter().any(|key| key.source == source))
}
