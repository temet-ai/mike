use std::sync::LazyLock;

use crate::bounded_map::BoundedMap;
use crate::session_state::contexts::ContextRow;

const CACHED_SESSIONS_CAP: usize = 4096;

static CURRENT: LazyLock<BoundedMap<String, ContextRow>> =
    LazyLock::new(|| BoundedMap::new(CACHED_SESSIONS_CAP));

pub fn current(session: &str) -> Option<ContextRow> {
    CURRENT.get(&session.to_owned())
}

pub fn known(session: &str) -> bool {
    CURRENT.contains(&session.to_owned())
}

pub fn remember(session: &str, row: ContextRow) {
    CURRENT.insert(session.to_owned(), row);
}

pub fn summary_is_new(session: &str, summary: &[u8; 32]) -> bool {
    current(session)
        .and_then(|row| row.summary_sha256)
        .is_none_or(|known| known.as_slice() != summary.as_slice())
}

#[cfg(test)]
#[path = "current_tests.rs"]
mod tests;
