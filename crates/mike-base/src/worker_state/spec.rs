use std::time::Duration;

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};

use crate::mike_state::failing::PassKind;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_roles::RoleSpec;

pub const MIN_RECORD_INTERVAL_SECS: i32 = 60;
pub const AWAITED_FINISH_FROM: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    Every(Duration),
    Window { tick: Duration },
    WindowOnce { tick: Duration },
    Event { backstop: Option<Duration> },
}

impl Cadence {
    pub fn kind(self) -> &'static str {
        match self {
            Cadence::Every(_) => "every",
            Cadence::Window { .. } => "window",
            Cadence::WindowOnce { .. } => "window_once",
            Cadence::Event { .. } => "event",
        }
    }

    pub fn cadence_secs(self) -> Option<i32> {
        match self {
            Cadence::Every(every) => Some(secs(every)),
            Cadence::Window { .. } | Cadence::WindowOnce { .. } => Some(86_400),
            Cadence::Event { backstop } => backstop.map(secs),
        }
    }

    pub fn tick(self) -> Option<Duration> {
        match self {
            Cadence::Every(every) => Some(every),
            Cadence::Window { tick } | Cadence::WindowOnce { tick } => Some(tick),
            Cadence::Event { backstop } => backstop,
        }
    }

    pub fn record_interval_secs(self) -> i32 {
        record_interval_of(self.tick())
    }

    pub fn awaited_finish(self) -> bool {
        match self {
            Cadence::Every(every) => every >= AWAITED_FINISH_FROM,
            Cadence::Window { .. } | Cadence::WindowOnce { .. } => true,
            Cadence::Event { .. } => false,
        }
    }
}

fn secs(duration: Duration) -> i32 {
    i32::try_from(duration.as_secs()).unwrap_or(i32::MAX)
}

fn record_interval_of(tick: Option<Duration>) -> i32 {
    tick.map_or(MIN_RECORD_INTERVAL_SECS, secs)
        .max(MIN_RECORD_INTERVAL_SECS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DueReason {
    InputChanged,
    Scheduled,
    WindowPass,
    WindowOnce,
    CatchUp,
    Manual,
    FirstEver,
}

impl DueReason {
    pub fn as_str(self) -> &'static str {
        match self {
            DueReason::InputChanged => "input_changed",
            DueReason::Scheduled => "scheduled",
            DueReason::WindowPass => "window_pass",
            DueReason::WindowOnce => "window_once",
            DueReason::CatchUp => "catch_up",
            DueReason::Manual => "manual",
            DueReason::FirstEver => "first_ever",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Event,
    Schedule,
    Manual,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Trigger::Event => "event",
            Trigger::Schedule => "schedule",
            Trigger::Manual => "manual",
        }
    }

    pub fn pass_kind(self) -> PassKind {
        match self {
            Trigger::Event => PassKind::Event,
            Trigger::Schedule | Trigger::Manual => PassKind::Scheduled,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    ToggleOff,
    DisabledSetting,
    LeaseHeldElsewhere,
    MachineFenced,
    NewerBuild,
    StateUnavailable,
    CannotServe,
    QuietWindow,
    Idle,
    BreakerOpen,
    NotFixHost,
    NoPersistence,
    UsageLimited,
    NoClient,
    NoHostMachine,
    NoClaudeHome,
    LocalFallback,
    NoTarget,
    NoBootId,
    NoService,
    RulesFailed,
    NoCheckout,
    ScriptDirMissing,
    CallLimitReached,
}

impl Skip {
    pub fn as_str(self) -> &'static str {
        match self {
            Skip::ToggleOff => "toggle_off",
            Skip::DisabledSetting => "disabled_setting",
            Skip::LeaseHeldElsewhere => "lease_held_elsewhere",
            Skip::MachineFenced => "machine_fenced",
            Skip::NewerBuild => "newer_build",
            Skip::StateUnavailable => "state_unavailable",
            Skip::CannotServe => "cannot_serve",
            Skip::QuietWindow => "quiet_window",
            Skip::Idle => "idle",
            Skip::BreakerOpen => "breaker_open",
            Skip::NotFixHost => "not_fix_host",
            Skip::NoPersistence => "no_persistence",
            Skip::UsageLimited => "usage_limited",
            Skip::NoClient => "no_client",
            Skip::NoHostMachine => "no_host_machine",
            Skip::NoClaudeHome => "no_claude_home",
            Skip::LocalFallback => "local_fallback",
            Skip::NoTarget => "no_target",
            Skip::NoBootId => "no_boot_id",
            Skip::NoService => "no_service",
            Skip::RulesFailed => "rules_failed",
            Skip::NoCheckout => "no_checkout",
            Skip::ScriptDirMissing => "script_dir_missing",
            Skip::CallLimitReached => "call_limit_reached",
        }
    }
}

impl Skip {
    pub fn is_admission_refusal(self) -> bool {
        matches!(
            self,
            Skip::LeaseHeldElsewhere
                | Skip::CannotServe
                | Skip::MachineFenced
                | Skip::NewerBuild
                | Skip::StateUnavailable
        )
    }

    pub fn in_words(self) -> String {
        self.as_str().replace('_', " ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub skip: Skip,
    pub detail: Option<String>,
}

impl Refusal {
    pub fn cannot_serve(reason: impl Into<String>) -> Self {
        Self::with_detail(Skip::CannotServe, reason)
    }

    pub fn with_detail(skip: Skip, reason: impl Into<String>) -> Self {
        Self {
            skip,
            detail: Some(reason.into()),
        }
    }

    pub fn in_words(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{}: {detail}", self.skip.in_words()),
            None => self.skip.in_words(),
        }
    }
}

impl From<Skip> for Refusal {
    fn from(skip: Skip) -> Self {
        Self { skip, detail: None }
    }
}

pub type SeedFn =
    for<'a> fn(&'a PersistHandle) -> BoxFuture<'a, Result<Option<DateTime<Utc>>, PersistError>>;

#[derive(Clone, Copy)]
pub struct WorkerSpec {
    pub name: &'static str,
    pub role: Option<&'static RoleSpec>,
    pub cadence: Cadence,
    pub seed: Option<SeedFn>,
    pub tick: Option<Duration>,
}

impl std::fmt::Debug for WorkerSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerSpec")
            .field("name", &self.name)
            .field("role", &self.role.map(|role| role.name))
            .field("cadence", &self.cadence)
            .field("seeded", &self.seed.is_some())
            .field("tick", &self.tick)
            .finish()
    }
}

impl WorkerSpec {
    pub const fn new(name: &'static str, cadence: Cadence) -> Self {
        Self {
            name,
            role: None,
            cadence,
            seed: None,
            tick: None,
        }
    }

    pub const fn ticks_every(mut self, tick: Duration) -> Self {
        self.tick = Some(tick);
        self
    }

    pub fn loop_tick(&self) -> Option<Duration> {
        self.tick.or(self.cadence.tick())
    }

    pub fn record_interval_secs(&self) -> i32 {
        record_interval_of(self.loop_tick())
    }

    pub const fn role(mut self, role: &'static RoleSpec) -> Self {
        self.role = Some(role);
        self
    }

    pub const fn seed(mut self, seed: SeedFn) -> Self {
        self.seed = Some(seed);
        self
    }

    pub fn lease_timeout_secs(&self) -> Option<i32> {
        let tick = self.loop_tick().unwrap_or(Duration::ZERO);
        self.role.map(|_| {
            secs(crate::store::persistence::worker_leases::lease_timeout(
                tick,
            ))
        })
    }
}

pub fn due_every(
    every: Duration,
    last_finished: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Option<DueReason> {
    let Some(last) = last_finished else {
        return Some(DueReason::FirstEver);
    };
    let every = chrono::Duration::from_std(every).unwrap_or(chrono::Duration::MAX);
    (now - last >= every).then_some(DueReason::Scheduled)
}

pub fn due_window_once(
    window_start: DateTime<Utc>,
    last_window_start: Option<DateTime<Utc>>,
) -> Option<DueReason> {
    (last_window_start != Some(window_start)).then_some(DueReason::WindowOnce)
}
