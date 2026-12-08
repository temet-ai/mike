use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedState {
    Alive,
    Stopped,
}

impl FeedState {
    pub fn as_str(self) -> &'static str {
        match self {
            FeedState::Alive => "alive",
            FeedState::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FeedFact {
    pub state: FeedState,
    pub since: DateTime<Utc>,
}

static FEED: LazyLock<watch::Sender<Option<FeedFact>>> = LazyLock::new(|| watch::channel(None).0);

pub fn alive(alive: bool) {
    let state = if alive {
        FeedState::Alive
    } else {
        FeedState::Stopped
    };
    let now = crate::worker_state::record::now_micros();
    FEED.send_if_modified(|fact| match fact {
        Some(held) if held.state == state => false,
        _ => {
            *fact = Some(FeedFact { state, since: now });
            true
        }
    });
}

pub fn current() -> Option<FeedFact> {
    *FEED.borrow()
}

pub fn is_alive() -> bool {
    current().is_some_and(|fact| fact.state == FeedState::Alive)
}

pub fn subscribe() -> watch::Receiver<Option<FeedFact>> {
    FEED.subscribe()
}
