use std::sync::{Arc, LazyLock};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::InForce;
use crate::store::persistence::state::mike_now::{MikeNowRow, WorkerRoleRow};
use crate::store::persistence::state::repeated_failures::RepeatedFailure;
use crate::store::persistence::{PersistError, PersistHandle};

pub const REFRESH_EVERY: Duration = Duration::from_secs(30);
pub const READ_DEADLINE: Duration = Duration::from_secs(2);
pub const ROLES_FRESH_FOR: TimeDelta = TimeDelta::minutes(2);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MikeState {
    pub read_at: Option<DateTime<Utc>>,
    pub machine: Option<Uuid>,
    pub machines: Vec<MikeNowRow>,
    pub roles: Vec<WorkerRoleRow>,
    pub failing: FailingNow,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FailingNow {
    pub read_at: Option<DateTime<Utc>>,
    pub rows: Vec<RepeatedFailure>,
}

impl FailingNow {
    pub fn known_at(&self, now: DateTime<Utc>) -> Option<&[RepeatedFailure]> {
        self.read_at
            .is_some_and(|at| now - at <= ROLES_FRESH_FOR)
            .then_some(self.rows.as_slice())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RolesAt<'a> {
    Known(&'a [WorkerRoleRow]),
    NotKnown { read_at: Option<DateTime<Utc>> },
}

impl<'a> RolesAt<'a> {
    pub fn known(self) -> Option<&'a [WorkerRoleRow]> {
        match self {
            Self::Known(roles) => Some(roles),
            Self::NotKnown { .. } => None,
        }
    }
}

pub fn not_known_since(what: &str, read_at: Option<DateTime<Utc>>) -> String {
    match read_at {
        Some(at) => format!(
            "{what} not known; last read at {}",
            at.format("%Y-%m-%d %H:%M:%S UTC")
        ),
        None => format!("{what} not known; not read since this process started"),
    }
}

impl MikeState {
    pub fn roles_at(&self, now: DateTime<Utc>) -> RolesAt<'_> {
        match self.read_at {
            Some(at) if now - at <= ROLES_FRESH_FOR => RolesAt::Known(&self.roles),
            read_at => RolesAt::NotKnown { read_at },
        }
    }

    pub fn this_machine(&self) -> Option<&MikeNowRow> {
        let machine = self.machine?;
        self.machines.iter().find(|row| row.machine_uuid == machine)
    }

    fn facts(&self) -> (Vec<MikeNowRow>, Vec<WorkerRoleRow>) {
        let machines = self
            .machines
            .iter()
            .cloned()
            .map(|mut row| {
                row.heartbeat_at = None;
                row.last_notice_at = None;
                row
            })
            .collect();
        let roles = self
            .roles
            .iter()
            .cloned()
            .map(|mut row| {
                row.heartbeat_at = None;
                row.heartbeat_age_secs = None;
                row
            })
            .collect();
        (machines, roles)
    }

    pub fn same_facts(&self, other: &MikeState) -> bool {
        self.machine == other.machine && self.facts() == other.facts()
    }
}

pub async fn read(
    persist: &PersistHandle,
    machine: Option<Uuid>,
) -> Result<MikeState, PersistError> {
    let mut state = read_machines(persist, machine).await?;
    state.failing = read_failing(persist, &state.machines).await;
    Ok(state)
}

async fn read_machines(
    persist: &PersistHandle,
    machine: Option<Uuid>,
) -> Result<MikeState, PersistError> {
    let (machines, roles) =
        tokio::try_join!(persist.read_mike_now(None), persist.read_worker_roles())?;
    Ok(MikeState {
        read_at: Some(Utc::now()),
        machine,
        machines,
        roles,
        failing: FailingNow::default(),
    })
}

async fn read_failing(persist: &PersistHandle, machines: &[MikeNowRow]) -> FailingNow {
    let read = persist.read_repeated_failures(machines);
    match tokio::time::timeout(READ_DEADLINE, read).await {
        Ok(Ok(rows)) => FailingNow {
            read_at: Some(Utc::now()),
            rows,
        },
        Ok(Err(error)) => failing_not_read(&error.to_string()),
        Err(_) => failing_not_read("timed out"),
    }
}

fn failing_not_read(reason: &str) -> FailingNow {
    tracing::warn!(
        reason,
        "what keeps failing was not read; the last one is kept"
    );
    FailingNow::default()
}

pub struct Cache {
    published: watch::Sender<Arc<MikeState>>,
    wake: Notify,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            published: watch::channel(Arc::new(MikeState::default())).0,
            wake: Notify::new(),
        }
    }
}

impl Cache {
    pub fn current(&self) -> Arc<MikeState> {
        self.published.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<MikeState>> {
        self.published.subscribe()
    }

    pub fn offer(&self, next: MikeState) -> bool {
        let next = Arc::new(next);
        self.published.send_if_modified(|held| {
            let changed = !held.same_facts(&next);
            *held = next.clone();
            changed
        })
    }

    pub fn poke(&self) {
        self.wake.notify_one();
    }
}

static CACHE: LazyLock<Cache> = LazyLock::new(Cache::default);

pub fn cache() -> &'static Cache {
    &CACHE
}

pub fn poke() {
    CACHE.poke();
}

pub async fn refresh_once(persist: &PersistHandle) {
    let machine = persist.host_machine();
    match tokio::time::timeout(READ_DEADLINE, read_machines(persist, machine)).await {
        Ok(Ok(mut state)) => {
            state.failing = read_failing(persist, &state.machines).await;
            if state.failing.read_at.is_none() {
                state.failing = CACHE.current().failing.clone();
            }
            CACHE.offer(state);
        }
        Ok(Err(error)) => kept_last(&error.to_string()),
        Err(_) => kept_last("timed out"),
    }
}

fn kept_last(reason: &str) {
    tracing::warn!(reason, "mike state not read; the last one is kept");
}

pub async fn run_refresher(persist: PersistHandle, in_force: InForce, shutdown: CancellationToken) {
    let mut settings = in_force.subscribe();
    loop {
        refresh_once(&persist).await;
        if !next_refresh(&mut settings, &shutdown).await {
            return;
        }
    }
}

async fn next_refresh(
    settings: &mut watch::Receiver<Option<i64>>,
    shutdown: &CancellationToken,
) -> bool {
    tokio::select! {
        biased;
        () = shutdown.cancelled() => false,
        _ = settings.changed() => true,
        () = CACHE.wake.notified() => true,
        () = tokio::time::sleep(REFRESH_EVERY) => true,
    }
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
