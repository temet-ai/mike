use std::time::Duration;

use chrono::{DateTime, Utc};

use super::wiring::{PassOutcome, mark_pass, run_checks};
use super::wiring_store::{Tally, apply};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::store::persistence::PersistHandle;
use crate::worker_state::{Cadence, DueReason, Ran, WorkerRecord, WorkerSpec};

const FIRST_PASS_DELAY: Duration = Duration::from_secs(300);
const PASS_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const SHORTEST_WAIT: Duration = Duration::from_secs(1);

pub const WORKER: WorkerSpec = WorkerSpec::new("wiring_liveness", Cadence::Every(PASS_INTERVAL));

pub fn spawn_wiring_liveness(
    persist: Option<PersistHandle>,
    tracker: &TaskTracker,
    shutdown: CancellationToken,
) {
    let Some(persist) = persist else {
        tracing::debug!("wiring_liveness: no persistence, not spawning");
        return;
    };
    tracker.spawn(async move {
        let record = crate::worker_state::record(Some(&persist), WORKER).await;
        loop {
            let wait = match record.due(Utc::now()).await {
                Some(DueReason::FirstEver) => FIRST_PASS_DELAY,
                Some(due) => {
                    recorded_pass(&persist, &record, due).await;
                    wait_until_due(&record, Utc::now())
                }
                None => wait_until_due(&record, Utc::now()),
            };
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep(wait) => {}
            }
            if record.last_finished().is_none() {
                recorded_pass(&persist, &record, DueReason::FirstEver).await;
            }
        }
    });
    tracing::info!(
        interval_secs = PASS_INTERVAL.as_secs(),
        "wiring_liveness: worker spawned"
    );
}

async fn recorded_pass(persist: &PersistHandle, record: &WorkerRecord, due: DueReason) {
    record.started();
    run_pass(persist).await;
    record.ran(Ran::scheduled(false, due)).await;
}

fn wait_until_due(record: &WorkerRecord, now: DateTime<Utc>) -> Duration {
    let every = chrono::Duration::from_std(PASS_INTERVAL).unwrap_or(chrono::Duration::MAX);
    record
        .last_finished()
        .and_then(|at| (at + every - now).to_std().ok())
        .unwrap_or(SHORTEST_WAIT)
        .max(SHORTEST_WAIT)
}

pub async fn run_pass(persist: &PersistHandle) {
    let now = Utc::now();
    let outcome = run_checks(persist.pool(), now).await;
    report_failures(&outcome);
    let stored = apply(persist.pool(), &outcome).await;
    report_stored(&outcome, stored);
    mark_pass(now);
}

fn report_stored(outcome: &PassOutcome, stored: Result<Tally, sqlx::Error>) {
    match stored {
        Ok(tally) => log_finished(outcome.findings.len(), tally),
        Err(error) => log_unstored(&error),
    }
}

fn log_finished(findings: usize, tally: Tally) {
    tracing::info!(
        findings,
        upserted = tally.upserted,
        resolved = tally.resolved,
        "wiring_liveness: pass finished"
    );
}

fn log_unstored(error: &sqlx::Error) {
    tracing::warn!(%error, "wiring_liveness: could not store the findings");
}

fn report_failures(outcome: &PassOutcome) {
    for (kind, error) in &outcome.failed {
        tracing::warn!(check = kind, %error, "wiring_liveness: a check failed");
    }
}
