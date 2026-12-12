use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use super::CallLimiter;
use crate::llm::link_state;
use crate::llm::usage::{LlmRole, ROLE_COUNT};
use crate::state_store::{Read, RowKey, RowValue, StateRow, StateStore, WindowRow};

pub const RATE: &str = "rate";
pub const CEILING: &str = "ceiling";

type WindowKey = (String, String, String);

const CAPACITY: usize = 1_024;

static WINDOWS: LazyLock<StateStore<WindowKey, WindowRow>> =
    LazyLock::new(|| StateStore::new("llm_limiter_windows", CAPACITY));
static LIVE: Mutex<Vec<Weak<CallLimiter>>> = Mutex::new(Vec::new());

impl StateRow<WindowKey> for WindowRow {
    fn row(key: &WindowKey, value: Option<&Self>) -> Option<(RowKey, RowValue)> {
        let (limiter, window, role) = key.clone();
        let value = value.map_or(RowValue::Delete, |row| RowValue::Window(*row));
        Some((
            RowKey::LimiterWindow {
                limiter,
                window,
                role,
            },
            value,
        ))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Saved {
    pub limiter: &'static str,
    pub window: &'static str,
    pub start: DateTime<Utc>,
}

fn key(saved: &Saved, role: LlmRole) -> WindowKey {
    (
        saved.limiter.to_owned(),
        saved.window.to_owned(),
        role.label().to_owned(),
    )
}

pub fn save(saved: &Saved, role: LlmRole, used: u32) {
    WINDOWS.put(
        key(saved, role),
        WindowRow {
            used: link_state::count(used),
            window_start: saved.start,
        },
    );
}

pub struct Loaded {
    pub start: Instant,
    pub start_wall: DateTime<Utc>,
    pub used: [u32; ROLE_COUNT],
}

pub fn load(
    limiter: &'static str,
    window: &'static str,
    span: Duration,
    now: Instant,
) -> Option<Loaded> {
    let probe = Saved {
        limiter,
        window,
        start: Utc::now(),
    };
    let rows: Vec<(LlmRole, WindowRow)> = LlmRole::ALL
        .into_iter()
        .filter_map(|role| match WINDOWS.get(&key(&probe, role)) {
            Read::Known(Some(row)) => Some((role, row)),
            _ => None,
        })
        .collect();
    let start_wall = rows.iter().map(|(_, row)| row.window_start).max()?;
    let age = (Utc::now() - start_wall).to_std().unwrap_or_default();
    if age >= span {
        return None;
    }
    let mut used = [0; ROLE_COUNT];
    for (role, row) in rows
        .iter()
        .filter(|(_, row)| row.window_start == start_wall)
    {
        if let Some(slot) = used.get_mut(role.index()) {
            *slot = link_state::uncount(row.used);
        }
    }
    Some(Loaded {
        start: now.checked_sub(age).unwrap_or(now),
        start_wall,
        used,
    })
}

pub(super) fn saved(mut limiter: CallLimiter, name: &'static str) -> Arc<CallLimiter> {
    {
        let now = Instant::now();
        let mut state = limiter.lock_state();
        state.rate.save_as(name, RATE, now);
        state.ceiling.save_as(name, CEILING, now);
    }
    limiter.scope = name;
    let limiter = Arc::new(limiter);
    LIVE.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Arc::downgrade(&limiter));
    limiter
}

pub fn restore(rows: Vec<(WindowKey, WindowRow)>) -> usize {
    let count = rows.len();
    WINDOWS.fill(rows, true);
    let live: Vec<Arc<CallLimiter>> = {
        let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
        live.retain(|weak| weak.strong_count() > 0);
        live.iter().filter_map(Weak::upgrade).collect()
    };
    let now = Instant::now();
    for limiter in live {
        let mut state = limiter.lock_state();
        state.rate.reload(now);
        state.ceiling.reload(now);
    }
    count
}

#[cfg(test)]
#[path = "persist_tests.rs"]
mod persist_tests;
