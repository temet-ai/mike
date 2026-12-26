use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::session_state::SweepPass;
use crate::worker_roles::{RoleSpec, SESSION_LIFECYCLE};
use crate::worker_state::{Cadence, DueReason, Ran, Refusal, WorkerRecord, WorkerSpec};

pub const PASS_EVERY: Duration = Duration::from_secs(3600);
const ROLE: &RoleSpec = &SESSION_LIFECYCLE;

pub const WORKER: WorkerSpec =
    WorkerSpec::new("session_lifecycle_sweep", Cadence::Every(PASS_EVERY)).role(ROLE);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassOutcome {
    Swept(SweepPass),
    NotAdmitted(Refusal),
    Failed(String),
}

pub fn spawn_session_lifecycle_sweep(
    persist: Option<PersistHandle>,
    shutdown: CancellationToken,
    tracker: &TaskTracker,
) {
    let Some(persist) = persist else {
        tracing::debug!("session_lifecycle_sweep: no persistence, not spawning");
        return;
    };
    tracker.spawn(run(persist, shutdown));
    tracing::info!(
        every_secs = PASS_EVERY.as_secs(),
        "session_lifecycle_sweep: spawned"
    );
}

async fn run(persist: PersistHandle, shutdown: CancellationToken) {
    let record = crate::worker_state::record(Some(&persist), WORKER).await;
    drive(PASS_EVERY, shutdown, || run_pass(&persist, Some(&record))).await;
}

pub(crate) async fn drive<F, Fut, T>(period: Duration, shutdown: CancellationToken, mut pass: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let mut interval = tokio::time::interval(period);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => break,
            _ = interval.tick() => {
                pass().await;
            }
        }
    }
}

pub async fn run_pass(persist: &PersistHandle, record: Option<&WorkerRecord>) -> PassOutcome {
    if let Err(refusal) = persist.worker_role_admission(ROLE, PASS_EVERY).await {
        return report(record, PassOutcome::NotAdmitted(refusal)).await;
    }
    if let Some(record) = record {
        record.started();
    }
    let outcome = match persist.sweep_session_state().await {
        Ok(pass) => {
            log_pass(&pass);
            PassOutcome::Swept(pass)
        }
        Err(error) => {
            tracing::warn!(error = %error, "session_lifecycle_sweep: pass failed");
            PassOutcome::Failed(error.to_string())
        }
    };
    report(record, outcome).await
}

async fn report(record: Option<&WorkerRecord>, outcome: PassOutcome) -> PassOutcome {
    let Some(record) = record else {
        return outcome;
    };
    match &outcome {
        PassOutcome::NotAdmitted(refusal) => record.refused(refusal.clone()),
        PassOutcome::Swept(pass) => {
            record
                .ran(Ran::scheduled(!pass.changed(), DueReason::Scheduled))
                .await;
        }
        PassOutcome::Failed(error) => {
            record
                .failed(error, Ran::scheduled(false, DueReason::Scheduled))
                .await;
        }
    }
    outcome
}

fn log_pass(pass: &SweepPass) {
    tracing::info!(
        lapsed = pass.lapsed,
        lapse_statements = pass.lapse_statements,
        kinds_filled = pass.kinds_filled,
        kind_statements = pass.kind_statements,
        kinds_given_back = pass.kinds_given_back,
        launchers_filled = pass.launchers_filled,
        launcher_statements = pass.launcher_statements,
        turns_taken_back = pass.turns_taken_back,
        "session_lifecycle_sweep: pass finished"
    );
}

#[cfg(test)]
#[path = "sweep_tests.rs"]
mod tests;
