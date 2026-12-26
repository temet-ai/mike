use std::collections::HashMap;
use std::sync::LazyLock;

use chrono::{DateTime, Duration, Utc};
use dashmap::DashMap;
use serde::Deserialize;
use uuid::Uuid;

const WAITS_AT_MOST: Duration = Duration::hours(1);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BackgroundCommand {
    pub id: String,
    #[serde(default)]
    pub command: String,
}

static WAITED_SINCE: LazyLock<DashMap<Uuid, HashMap<String, DateTime<Utc>>>> =
    LazyLock::new(DashMap::new);

pub fn awaited(
    session: Uuid,
    running: &[BackgroundCommand],
    now: DateTime<Utc>,
) -> Option<&BackgroundCommand> {
    if running.is_empty() {
        WAITED_SINCE.remove(&session);
        return None;
    }
    let mut since = WAITED_SINCE.entry(session).or_default();
    since.retain(|id, _| running.iter().any(|command| command.id == *id));
    for command in running {
        since.entry(command.id.clone()).or_insert(now);
    }
    running
        .iter()
        .find(|command| now - since[&command.id] < WAITS_AT_MOST)
}

#[cfg(test)]
#[path = "stop_commands_tests.rs"]
mod tests;
