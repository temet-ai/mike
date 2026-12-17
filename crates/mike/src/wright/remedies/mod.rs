use crate::store::persistence::web_repo::WebPersist as _;
use std::time::Duration;

use serde::Serialize;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::mike_state::InForce;
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistError;
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerRecord, WorkerSpec};

pub(crate) mod dispatch;
pub(crate) mod filter_rule;
pub(crate) mod fleet;
pub(crate) mod mail;
pub(crate) mod owners;
pub(crate) mod runner;
pub(crate) mod setting;
pub(crate) mod undo;

#[cfg(test)]
mod fixtures_tests;
#[cfg(test)]
mod fleet_tests;
#[cfg(test)]
mod measure_tests;
#[cfg(test)]
mod runner_tests;
#[cfg(test)]
mod takeover_tests;
#[cfg(test)]
mod undo_tests;
#[cfg(test)]
mod wake_tests;

pub(crate) use owners::{Halt, Owners};
pub(crate) use runner::{PassReport, pass};

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::WRIGHT_REMEDIES;
const TOGGLE_POLL: Duration = Duration::from_secs(15);
const MAX_GAP: Duration = Duration::from_secs(5 * 60);
pub const WORKER: WorkerSpec = WorkerSpec::new(
    "wright_remedies",
    Cadence::Event {
        backstop: Some(MAX_GAP),
    },
)
.role(LEASE_ROLE);
pub(crate) const PAUSE_AFTER_REFUSALS: i32 = 3;
pub(crate) const TURN_OFF_AFTER_INEFFECTIVE: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    NotifyUndeliveredSender,
    SetSetting,
    DisableFilterRule,
}

impl Action {
    pub(crate) const ALL: [Action; 3] = [
        Action::NotifyUndeliveredSender,
        Action::SetSetting,
        Action::DisableFilterRule,
    ];

    pub(crate) fn code(self) -> &'static str {
        match self {
            Action::NotifyUndeliveredSender => "notify_undelivered_sender",
            Action::SetSetting => "set_setting",
            Action::DisableFilterRule => "disable_filter_rule",
        }
    }

    pub(crate) fn from_code(code: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|action| action.code() == code)
    }

    pub(crate) fn can_undo(self) -> bool {
        matches!(self, Action::SetSetting | Action::DisableFilterRule)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Wake {
    last_run: Option<i64>,
    last_pass: Option<Instant>,
}

impl Wake {
    pub(crate) fn due(&mut self, latest_run: Option<i64>, now: Instant) -> bool {
        let fresh = latest_run.is_some() && latest_run != self.last_run;
        let idle = self
            .last_pass
            .is_none_or(|last| now.duration_since(last) >= MAX_GAP);
        if !fresh && !idle {
            return false;
        }
        self.last_run = latest_run;
        self.last_pass = Some(now);
        true
    }
}

fn log_not_spawned(reason: &str) {
    tracing::debug!(reason, "wright: remedies worker not spawned");
}

fn log_pass(report: &PassReport) {
    log_turned_off(report);
    log_totals(report);
}

fn log_turned_off(report: &PassReport) {
    for measured in report.measured.iter().filter(|m| m.turned_off) {
        tracing::warn!(
            remedy = %measured.remedy,
            ineffective_runs = measured.ineffective_runs,
            "wright: a known fix did not move its measure and was turned off"
        );
    }
}

fn log_totals(report: &PassReport) {
    tracing::info!(
        verified = report.verified,
        refused = report.refused,
        failed = report.failed,
        deferred = report.deferred,
        paused = report.paused,
        measured = report.measured.len(),
        "wright: remedies pass"
    );
}

pub fn spawn_remedies_worker(state: &AppState) {
    let Some(owners) = Owners::from_state(state) else {
        return log_not_spawned("no persistence");
    };
    let toggles = state.in_force.clone();
    state
        .tracker
        .spawn(run_loop(owners, toggles, state.shutdown()));
    tracing::info!(
        poll_secs = TOGGLE_POLL.as_secs(),
        "wright: remedies worker spawned"
    );
}

async fn run_loop(owners: Owners, toggles: InForce, shutdown: CancellationToken) {
    let record = crate::worker_state::record(Some(&owners.persist), WORKER).await;
    let mut wake = Wake::default();
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep(TOGGLE_POLL) => {}
        }
        step(&owners, &toggles, &mut wake, &record).await;
    }
}

pub(crate) async fn step(
    owners: &Owners,
    toggles: &InForce,
    wake: &mut Wake,
    record: &WorkerRecord,
) {
    if toggles.toggles().wright {
        tick(owners, wake, record).await;
    } else {
        record.skipped(Skip::ToggleOff);
    }
}

async fn latest_check_run(owners: &Owners) -> Result<Option<i64>, PersistError> {
    if let Some(feed) = owners.persist.feed_memos.fed_feed() {
        let runs = feed.generations(&[RowChangedTable::WrightCheckRuns], &[], &[]);
        return Ok(runs
            .first()
            .map(|run| i64::try_from(*run).unwrap_or(i64::MAX)));
    }
    owners.persist.web().latest_wright_check_run().await
}

async fn tick(owners: &Owners, wake: &mut Wake, record: &WorkerRecord) {
    let latest = match latest_check_run(owners).await {
        Ok(latest) => latest,
        Err(e) => return log_latest_failed(&e),
    };
    if !wake.due(latest, Instant::now()) {
        return;
    }
    if let Err(refusal) = owners
        .persist
        .worker_role_admission(LEASE_ROLE, MAX_GAP)
        .await
    {
        return record.refused(refusal);
    }
    run_pass(owners, record).await;
}

async fn run_pass(owners: &Owners, record: &WorkerRecord) {
    record.started();
    match pass(owners).await {
        Ok(report) => {
            log_pass(&report);
            let ran = Ran::scheduled(report_is_empty(&report), DueReason::Scheduled);
            record.ran(ran).await;
        }
        Err(e) => {
            log_pass_failed(&e);
            let ran = Ran::scheduled(false, DueReason::Scheduled);
            record.failed(&e.to_string(), ran).await;
        }
    }
}

fn report_is_empty(report: &PassReport) -> bool {
    report.verified + report.refused + report.failed + report.deferred + report.paused == 0
        && report.measured.is_empty()
}

fn log_latest_failed(error: &impl std::fmt::Display) {
    tracing::warn!(error = %error, "wright: cannot read the latest check run");
}

fn log_pass_failed(error: &impl std::fmt::Display) {
    tracing::warn!(error = %error, "wright: remedies pass failed");
}
