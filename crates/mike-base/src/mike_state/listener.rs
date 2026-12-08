use std::sync::LazyLock;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use tokio::sync::watch;

pub const NOTICE_RECORDED_EVERY: TimeDelta = TimeDelta::minutes(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenerState {
    Connecting,
    Connected,
    BackingOff,
}

impl ListenerState {
    pub fn as_str(self) -> &'static str {
        match self {
            ListenerState::Connecting => "connecting",
            ListenerState::Connected => "connected",
            ListenerState::BackingOff => "backing_off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ListenerFact {
    pub state: ListenerState,
    pub since: DateTime<Utc>,
    pub last_notice_at: Option<DateTime<Utc>>,
}

static LISTENER: LazyLock<watch::Sender<Option<ListenerFact>>> =
    LazyLock::new(|| watch::channel(None).0);

pub fn set(state: ListenerState) {
    let now = crate::worker_state::record::now_micros();
    LISTENER.send_if_modified(|fact| match fact {
        Some(held) if held.state == state => false,
        _ => {
            *fact = Some(ListenerFact {
                state,
                since: now,
                last_notice_at: fact.and_then(|held| held.last_notice_at),
            });
            true
        }
    });
}

pub fn noticed() {
    let now = crate::worker_state::record::now_micros();
    LISTENER.send_if_modified(|fact| {
        let Some(held) = fact else {
            return false;
        };
        let due = held
            .last_notice_at
            .is_none_or(|at| now - at >= NOTICE_RECORDED_EVERY);
        if due {
            held.last_notice_at = Some(now);
        }
        due
    });
}

pub fn current() -> Option<ListenerFact> {
    *LISTENER.borrow()
}

pub fn is_connected() -> bool {
    current().is_some_and(|fact| fact.state == ListenerState::Connected)
}

pub fn subscribe() -> watch::Receiver<Option<ListenerFact>> {
    LISTENER.subscribe()
}
