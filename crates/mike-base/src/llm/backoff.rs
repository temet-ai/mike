use std::sync::Mutex;
use std::time::Duration;

use super::link_state;
use super::model_ref::Provider;
use crate::state_store::LinkRow;

#[cfg(test)]
#[path = "backoff_tests.rs"]
pub mod backoff_tests;

const BASE_DELAY: Duration = Duration::from_secs(2);
pub const MAX_DELAY: Duration = Duration::from_secs(60);
const TRANSPORTS: usize = 5;

#[derive(Default)]
pub struct TimeoutBackoff {
    streaks: Mutex<[u32; TRANSPORTS]>,
    saved: bool,
}

fn slot(provider: Provider) -> usize {
    match provider {
        Provider::OpenRouter => 0,
        Provider::Claude => 1,
        Provider::Codex => 2,
        Provider::Local => 3,
        Provider::Agy => 4,
    }
}

pub fn delay_for(streak: u32) -> Duration {
    match streak {
        0 => Duration::ZERO,
        n => BASE_DELAY
            .checked_mul(1u32 << (n - 1).min(6))
            .map_or(MAX_DELAY, |d| d.min(MAX_DELAY)),
    }
}

impl TimeoutBackoff {
    pub fn pause(&self, provider: Provider) -> Duration {
        let streaks = self.streaks.lock().unwrap_or_else(|e| e.into_inner());
        delay_for(streaks[slot(provider)])
    }

    pub fn record(&self, provider: Provider, timed_out: bool) -> u32 {
        let mut streaks = self.streaks.lock().unwrap_or_else(|e| e.into_inner());
        let streak = &mut streaks[slot(provider)];
        *streak = if timed_out {
            streak.saturating_add(1)
        } else {
            0
        };
        let now = *streak;
        drop(streaks);
        if self.saved {
            save(provider, now);
        }
        now
    }

    fn restore(&self, provider: Provider, streak: u32) {
        let mut streaks = self.streaks.lock().unwrap_or_else(|e| e.into_inner());
        streaks[slot(provider)] = streak;
    }
}

fn save(provider: Provider, streak: u32) {
    let key = link_state::provider_key(provider.as_str());
    let row = LinkRow {
        timeout_streak: link_state::count(streak),
        recent_calls: (streak > 0).then(chrono::Utc::now).into_iter().collect(),
        failing_since: link_state::failing_since(&key, streak > 0),
        ..LinkRow::default()
    };
    link_state::save(&key, row);
}

pub(crate) fn restore(provider: &str, row: &LinkRow) {
    if let Some(provider) = Provider::ALL.into_iter().find(|p| p.as_str() == provider) {
        GLOBAL.restore(provider, link_state::uncount(row.timeout_streak));
    }
}

static GLOBAL: TimeoutBackoff = TimeoutBackoff {
    streaks: Mutex::new([0; TRANSPORTS]),
    saved: true,
};

pub fn pause(provider: Provider) -> Duration {
    GLOBAL.pause(provider)
}

pub fn record(provider: Provider, timed_out: bool) -> u32 {
    GLOBAL.record(provider, timed_out)
}
