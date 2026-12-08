use std::time::Duration;

use tokio::sync::broadcast::error::RecvError;

use super::phrase_point;
use crate::base_state::BaseState;
use crate::store::models::ProxyEvent;
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerSpec};

pub const WORKER: WorkerSpec = WorkerSpec::new("phrase_filter", Cadence::Event { backstop: None });

const WAITING_EVERY: Duration = Duration::from_secs(60);

pub fn spawn_phrase_filter(base: &BaseState) {
    let mut rx = base.event_tx.subscribe();
    let base = base.clone();
    let shutdown = base.shutdown();
    let tracker = base.tracker.clone();
    base.tracker.clone().spawn(async move {
        let record = crate::worker_state::record(base.persist(), WORKER).await;
        loop {
            let received = tokio::select! {
                () = shutdown.cancelled() => return,
                received = rx.recv() => received,
                () = tokio::time::sleep(WAITING_EVERY) => {
                    record.waiting();
                    continue;
                }
            };
            match received {
                Ok(ProxyEvent::DiagnosticReady {
                    id,
                    count,
                    accumulated_text,
                }) if count > 0 => {
                    let Some(env) = base.decision_env() else {
                        record.skipped(Skip::NoClient);
                        continue;
                    };
                    let store = base.store.clone();
                    tracker.spawn(async move {
                        phrase_point::filter_stored(&env, &store, id, &accumulated_text).await;
                    });
                    record
                        .ran(Ran::scheduled(false, DueReason::Scheduled))
                        .await;
                }
                Err(RecvError::Closed) => return,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
            }
        }
    });
    tracing::info!("diagnostic phrase filter: spawned");
}
