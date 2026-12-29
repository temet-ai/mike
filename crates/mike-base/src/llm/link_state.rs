use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::circuit_breaker::BreakerState;
use crate::state_store::{LinkRow, Read, RowKey, RowValue, StateRow, StateStore};

pub const STEERING: &str = "steering";
pub const CLAUDE_CLI: &str = "claude_cli";
pub const CLAUDE_ACCOUNT: &str = "claude_account";
pub const DECISIONS: &str = "decisions";
pub const RERANK: &str = "rerank";
pub const SIDE_CALL_FALLBACK: &str = "side_call_fallback";

const CAPACITY: usize = 4_096;

static LINKS: LazyLock<StateStore<String, LinkRow>> =
    LazyLock::new(|| StateStore::new("llm_links", CAPACITY));
static KEYS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static RESTORED: AtomicU64 = AtomicU64::new(0);

impl StateRow<String> for LinkRow {
    fn row(key: &String, value: Option<&Self>) -> Option<(RowKey, RowValue)> {
        let value = value.map_or(RowValue::Delete, |row| RowValue::Link(row.clone()));
        Some((RowKey::LlmLink { link: key.clone() }, value))
    }
}

pub fn role_key(role: &str) -> String {
    format!("role:{role}")
}

pub fn provider_key(provider: &str) -> String {
    format!("provider:{provider}")
}

pub fn side_call_key(model: &str) -> String {
    format!("side_call:{model}")
}

pub fn get(key: &str) -> Option<LinkRow> {
    match LINKS.get(&key.to_owned()) {
        Read::Known(row) => row,
        Read::Unknown => None,
    }
}

pub fn save(key: &str, row: LinkRow) {
    if row == LinkRow::default() {
        clear(key);
        return;
    }
    if get(key).as_ref() == Some(&row) {
        return;
    }
    note_key(key);
    LINKS.put(key.to_owned(), row);
}

pub fn clear(key: &str) {
    if get(key).is_none() {
        return;
    }
    LINKS.delete(key.to_owned());
}

pub fn failing_since(key: &str, failing: bool) -> Option<DateTime<Utc>> {
    if !failing {
        return None;
    }
    get(key)
        .and_then(|row| row.failing_since)
        .or_else(|| Some(Utc::now()))
}

pub fn restored_epoch() -> u64 {
    RESTORED.load(Ordering::Acquire)
}

pub fn restore(rows: Vec<(String, LinkRow)>) -> usize {
    let count = rows.len();
    for (key, _) in &rows {
        note_key(key);
    }
    LINKS.fill(rows.clone(), true);
    for (key, row) in &rows {
        apply(key, row);
    }
    RESTORED.fetch_add(1, Ordering::AcqRel);
    count
}

fn apply(key: &str, row: &LinkRow) {
    match key {
        STEERING => super::health::restore(row),
        CLAUDE_CLI => super::claude::limit::GATE.restore(row),
        CLAUDE_ACCOUNT => super::claude::account::HOLD.restore(row),
        DECISIONS => super::decisions::breaker::SHARED.restore(row),
        _ => {
            if let Some(role) = key.strip_prefix("role:") {
                super::outage::restore(role, row);
            } else if let Some(provider) = key.strip_prefix("provider:") {
                super::backoff::restore(provider, row);
            }
        }
    }
}

pub fn open_links() -> Value {
    let now = Utc::now();
    let keys: Vec<String> = KEYS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .cloned()
        .collect();
    let open: Vec<Value> = keys
        .iter()
        .filter_map(|key| {
            let row = get(key)?;
            let until = [row.open_until, row.hold_until]
                .into_iter()
                .flatten()
                .max()
                .filter(|at| *at > now)?;
            Some(json!({
                "link": key,
                "open_until": until,
                "cooldown_ms": row.cooldown_ms.or(row.hold_wait_ms),
            }))
        })
        .collect();
    Value::Array(open)
}

fn note_key(key: &str) {
    let mut keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    if !keys.contains(key) {
        keys.insert(key.to_owned());
    }
}

pub fn wall(at: Instant) -> DateTime<Utc> {
    let now = Instant::now();
    let utc = Utc::now();
    if at >= now {
        utc + chrono::Duration::from_std(at - now).unwrap_or_default()
    } else {
        utc - chrono::Duration::from_std(now - at).unwrap_or_default()
    }
}

pub fn instant(at: DateTime<Utc>) -> Option<Instant> {
    let now = Instant::now();
    let ahead = at - Utc::now();
    match ahead.to_std() {
        Ok(ahead) => now.checked_add(ahead),
        Err(_) => now.checked_sub((-ahead).to_std().ok()?),
    }
}

pub fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

pub fn duration(ms: Option<i64>) -> Duration {
    Duration::from_millis(ms.and_then(|ms| u64::try_from(ms).ok()).unwrap_or(0))
}

pub fn count(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

pub fn uncount(n: i32) -> u32 {
    u32::try_from(n).unwrap_or(0)
}

pub fn breaker_row(key: &str, state: BreakerState) -> LinkRow {
    if state.failures == 0 && state.open_until.is_none() {
        return LinkRow::default();
    }
    LinkRow {
        failures: count(state.failures),
        failing_since: failing_since(key, true),
        open_until: state.open_until.map(wall),
        cooldown_ms: Some(millis(state.cooldown)),
        ..LinkRow::default()
    }
}

pub fn breaker_state(row: &LinkRow) -> BreakerState {
    BreakerState {
        failures: uncount(row.failures),
        cooldown: duration(row.cooldown_ms),
        open_until: row.open_until.and_then(instant),
    }
}

#[cfg(test)]
#[path = "link_state_tests.rs"]
mod link_state_tests;
