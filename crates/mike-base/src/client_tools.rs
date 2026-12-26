use std::collections::BTreeSet;
use std::sync::LazyLock;
use std::time::Duration;

use dashmap::DashMap;
use tokio::sync::Notify;
use tokio::time::Instant;

pub const THREAD_TOOLS: &str = "thread_tools";
pub const MAIL_TOOLS: &str = "mail_tools";
pub const GROUPS: [&str; 2] = [THREAD_TOOLS, MAIL_TOOLS];

pub const COUNTS_FOR: Duration = Duration::from_secs(10 * 60);
const MAX_SESSIONS: usize = 16_384;

struct Named {
    groups: BTreeSet<&'static str>,
    at: Instant,
}

static NAMED: LazyLock<DashMap<String, Named>> = LazyLock::new(DashMap::new);
static CHANGED: LazyLock<Notify> = LazyLock::new(Notify::new);

pub fn group(name: &str) -> Option<&'static str> {
    GROUPS.iter().copied().find(|known| *known == name)
}

pub fn announce(session: &str, groups: &[&'static str]) {
    if groups.is_empty() {
        return;
    }
    let now = Instant::now();
    if NAMED.len() >= MAX_SESSIONS && !NAMED.contains_key(session) {
        NAMED.retain(|_, named| now.duration_since(named.at) < COUNTS_FOR);
    }
    NAMED.insert(
        session.to_owned(),
        Named {
            groups: groups.iter().copied().collect(),
            at: now,
        },
    );
    CHANGED.notify_waiters();
}

pub fn announced(session: &str) -> Vec<&'static str> {
    NAMED
        .get(session)
        .filter(|named| named.at.elapsed() < COUNTS_FOR)
        .map(|named| named.groups.iter().copied().collect())
        .unwrap_or_default()
}

pub fn forget(session: &str) {
    NAMED.remove(session);
}

pub fn has(session: &str, group: &str) -> bool {
    NAMED
        .get(session)
        .is_some_and(|named| named.groups.contains(group))
}

pub async fn wait_for(session: &str, at_most: Duration) -> Vec<&'static str> {
    let deadline = Instant::now() + at_most;
    loop {
        let changed = CHANGED.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        let groups = announced(session);
        if !groups.is_empty() || tokio::time::timeout_at(deadline, changed).await.is_err() {
            return groups;
        }
    }
}

#[cfg(test)]
#[path = "client_tools_tests.rs"]
mod tests;
