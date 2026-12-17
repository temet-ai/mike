use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, OnceLock};

use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use super::jobs::Job;
use super::runner::RunResult;
use crate::mike_state::InForce;
use crate::worker_state::Refusal;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Trigger {
    Schedule,
    Manual,
}

impl Trigger {
    pub(super) fn as_db(self) -> &'static str {
        match self {
            Self::Schedule => "schedule",
            Self::Manual => "manual",
        }
    }

    pub(super) fn from_db(value: &str) -> Self {
        if value == "manual" {
            Self::Manual
        } else {
            Self::Schedule
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunRecord {
    pub(crate) trigger: Trigger,
    pub(crate) started_at: DateTime<Utc>,
    pub(crate) finished_at: DateTime<Utc>,
    pub(crate) duration_ms: u64,
    pub(crate) result: RunResult,
    pub(crate) tail: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Control {
    pub(crate) started: bool,
    pub(crate) process_started_at: Option<DateTime<Utc>>,
    pub(crate) root: Option<PathBuf>,
    pub(crate) script_dir_missing: bool,
    pub(crate) needs_checkout: bool,
    pub(crate) running_since: Option<DateTime<Utc>>,
    pub(crate) run_requested_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct JobStatus {
    pub(crate) started: bool,
    pub(crate) process_started_at: Option<DateTime<Utc>>,
    pub(crate) enabled: bool,
    pub(crate) this_machine: Option<Uuid>,
    pub(crate) refusal: Option<Refusal>,
    pub(crate) root: Option<PathBuf>,
    pub(crate) script_dir_missing: bool,
    pub(crate) needs_checkout: bool,
    pub(crate) running_since: Option<DateTime<Utc>>,
    pub(crate) run_requested_at: Option<DateTime<Utc>>,
    pub(crate) last_started_at: Option<DateTime<Utc>>,
    pub(crate) last_scheduled_started_at: Option<DateTime<Utc>>,
    pub(crate) last_run: Option<RunRecord>,
    pub(crate) consecutive_failures: u32,
    pub(crate) retry_after: Option<DateTime<Utc>>,
    pub(crate) next_run_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RunFacts {
    pub(crate) last_started_at: Option<DateTime<Utc>>,
    pub(crate) last_scheduled_started_at: Option<DateTime<Utc>>,
    pub(crate) last_run: Option<RunRecord>,
    pub(crate) consecutive_failures: u32,
    pub(crate) retry_after: Option<DateTime<Utc>>,
    pub(crate) next_run_at: Option<DateTime<Utc>>,
}

type ControlMap = BTreeMap<&'static str, Control>;

static CONTROL: LazyLock<ArcSwap<ControlMap>> =
    LazyLock::new(|| ArcSwap::from_pointee(ControlMap::new()));
static IN_FORCE: OnceLock<InForce> = OnceLock::new();

pub(crate) fn install_in_force(in_force: &InForce) {
    let _already = IN_FORCE.set(in_force.clone());
}

pub(crate) fn control(name: &str) -> Control {
    CONTROL.load().get(name).cloned().unwrap_or_default()
}

pub(super) fn update(name: &'static str, change: impl Fn(&mut Control)) {
    CONTROL.rcu(|old| {
        let mut next = (**old).clone();
        change(next.entry(name).or_default());
        Arc::new(next)
    });
}

#[cfg(test)]
pub(crate) fn replace_for_tests(name: &'static str, control: &Control) {
    update(name, |held| *held = control.clone());
}

pub(crate) fn enabled(job: &Job) -> bool {
    IN_FORCE
        .get()
        .and_then(|in_force| {
            in_force
                .load()
                .shared
                .get(job.enabled_key)
                .and_then(serde_json::Value::as_bool)
        })
        .unwrap_or(job.enabled_by_default)
}

fn refusal_now(job: &Job) -> Option<Refusal> {
    let record = crate::worker_state::find(&super::spec::name_of(job))?;
    record.last_refusal().filter(|refusal| {
        refusal.skip.is_admission_refusal()
            && record.row().boot_id == crate::mike_state::current_boot()
    })
}

pub(crate) fn status_now(job: &Job, facts: RunFacts) -> JobStatus {
    let held = control(job.name);
    JobStatus {
        started: held.started,
        process_started_at: held.process_started_at,
        enabled: enabled(job),
        this_machine: None,
        refusal: refusal_now(job),
        root: held.root,
        script_dir_missing: held.script_dir_missing,
        needs_checkout: held.needs_checkout,
        running_since: held.running_since,
        run_requested_at: held.run_requested_at,
        last_started_at: held.running_since.max(facts.last_started_at),
        last_scheduled_started_at: facts.last_scheduled_started_at,
        last_run: facts.last_run,
        consecutive_failures: facts.consecutive_failures,
        retry_after: facts.retry_after,
        next_run_at: if held.needs_checkout {
            None
        } else {
            facts.next_run_at
        },
    }
}
