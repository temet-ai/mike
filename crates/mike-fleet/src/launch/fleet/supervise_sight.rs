use std::sync::LazyLock;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use dashmap::DashMap;
use uuid::Uuid;

use super::{SILENT_AFTER, passed};
use crate::store::persistence::fleet::LastStep;

const SLEPT: TimeDelta = TimeDelta::seconds(30);

static WATCHES: LazyLock<DashMap<String, Watch>> = LazyLock::new(DashMap::new);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Watch {
    since: DateTime<Utc>,
    looked_at: DateTime<Utc>,
    uptime: Duration,
}

impl Watch {
    pub fn begin(now: DateTime<Utc>, uptime: Duration) -> Self {
        Self {
            since: now - TimeDelta::from_std(uptime).unwrap_or_default(),
            looked_at: now,
            uptime,
        }
    }

    pub fn look(&mut self, now: DateTime<Utc>, uptime: Duration) -> bool {
        let awake = TimeDelta::from_std(uptime.saturating_sub(self.uptime)).unwrap_or_default();
        let was_away =
            now - self.looked_at - awake > SLEPT || passed(self.looked_at, now, SILENT_AFTER);
        if was_away {
            self.since = now;
        }
        self.looked_at = now;
        self.uptime = uptime;
        was_away
    }

    pub fn since(&self) -> DateTime<Utc> {
        self.since
    }
}

pub fn watched_since(run: &str, now: DateTime<Utc>, uptime: Duration) -> Option<DateTime<Utc>> {
    let mut watch = WATCHES
        .entry(run.to_owned())
        .or_insert_with(|| Watch::begin(now, uptime));
    let was_away = watch.look(now, uptime);
    (!was_away).then(|| watch.since())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sight {
    pub step: Option<LastStep>,
    pub last_seen: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KillOrder {
    pub sight: Sight,
    pub failed: String,
}

#[async_trait::async_trait]
pub trait Closer: Send + Sync {
    async fn has_open_request(&self, session: Uuid) -> bool;
    async fn sight(&self, session: Uuid) -> Result<Sight, String>;
    async fn close_and_see(&self, session: Uuid) -> Result<(), String>;
    async fn count_failed(&self, key: &str);
}

pub async fn close_silent(
    closer: &impl Closer,
    session: Uuid,
    order: &KillOrder,
) -> Result<(), String> {
    if closer.has_open_request(session).await {
        return Err("the seat has a request under way".to_string());
    }
    if closer.sight(session).await? != order.sight {
        return Err("the seat went on since the decision to close it".to_string());
    }
    let closed = closer.close_and_see(session).await;
    if closed.is_err() {
        closer.count_failed(&order.failed).await;
    }
    closed
}
