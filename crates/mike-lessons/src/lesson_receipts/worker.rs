use std::time::Duration;

use chrono::Utc;
use serde_json::json;
use tokio::time::{MissedTickBehavior, interval};

use super::sweep::{Settled, sweep};
use crate::state::AppState;
use crate::store::persistence::PersistError;
use crate::worker_roles::{Need, RoleSpec};
use crate::worker_state::{Cadence, DueReason, Ran, RunResult, WorkerSpec, find_or_open};

const TICK_INTERVAL: Duration = Duration::from_secs(600);

pub static ROLE: RoleSpec = RoleSpec {
    name: "lesson_receipts",
    needs: Need::None,
};

pub const WORKER: WorkerSpec =
    WorkerSpec::new("lesson_receipts", Cadence::Every(TICK_INTERVAL)).role(&ROLE);

pub fn spawn_lesson_receipts(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("lesson_receipts: no persistence; not spawning");
        return;
    };
    let shutdown = state.shutdown();
    state.tracker().spawn(async move {
        let record = find_or_open(Some(&persist), WORKER).await;
        let mut ticker = interval(TICK_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => match persist.worker_role_admission(&ROLE, TICK_INTERVAL).await {
                    Err(refusal) => record.refused(refusal),
                    Ok(()) => {
                        record.started();
                        let result = result_of(sweep(&persist, Utc::now()).await);
                        let idle = !result.useful;
                        record.ran_with(result, Ran::scheduled(idle, DueReason::Scheduled)).await;
                    }
                },
            }
        }
    });
}

pub fn result_of(swept: Result<Settled, PersistError>) -> RunResult {
    match swept {
        Ok(settled) => RunResult {
            reason: None,
            counts: json!({
                "looked_at": settled.looked_at,
                "written": settled.written,
                "settled": settled.settled,
                "verdicts_confirmed": settled.confirmed,
                "draws_read": settled.draws,
                "past_decisions_linked": settled.past_linked,
                "kept_back_read": settled.kept_back,
            }),
            useful: settled.written > 0
                || settled.confirmed > 0
                || settled.draws > 0
                || settled.past_linked > 0
                || settled.kept_back > 0,
            error: None,
        },
        Err(error) => {
            tracing::warn!(%error, "lesson_receipts: the sweep failed");
            RunResult {
                reason: None,
                counts: json!({}),
                useful: false,
                error: Some(error.to_string()),
            }
        }
    }
}
