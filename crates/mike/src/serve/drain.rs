use std::sync::Arc;
use std::time::Duration;

use tokio::sync::RwLock;
use tokio_util::task::TaskTracker;

use crate::llm::decisions::trace;
use crate::store::RequestStore;
use crate::store::persistence::PersistHandle;

pub(super) const TRACKER_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) const RETRIES_TIMEOUT: Duration = Duration::from_secs(10);

const DECISIONS_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DrainOutcome {
    Completed,
    TimedOut { unfinished_tasks: usize },
}

pub(crate) async fn finish_captures(
    store: &Arc<RwLock<RequestStore>>,
    tracker: TaskTracker,
    limit: Duration,
) -> DrainOutcome {
    RequestStore::write_held_requests_at_shutdown(store).await;
    let drained = drain_tracker(tracker, limit).await;
    RequestStore::write_open_requests_at_shutdown(store).await;
    drained
}

pub(super) async fn drain_tracker(tracker: TaskTracker, limit: Duration) -> DrainOutcome {
    tracker.close();
    match tokio::time::timeout(limit, tracker.wait()).await {
        Ok(()) => DrainOutcome::Completed,
        Err(_) => DrainOutcome::TimedOut {
            unfinished_tasks: tracker.len(),
        },
    }
}

pub(super) async fn finish_decisions(persist: Option<&PersistHandle>) {
    let Some(persist) = persist else {
        return;
    };
    let lost = trace::settled_within(persist, DECISIONS_TIMEOUT).await;
    if lost > 0 {
        tracing::error!(
            lost,
            "decisions: mike stopped before every capture row was written"
        );
    }
}

pub(super) fn none_lost(lost: usize) -> anyhow::Result<()> {
    if lost == 0 {
        return Ok(());
    }
    let message = format!("mike stopped with {lost} request(s) not recorded; they are lost");
    tracing::error!("{message}");
    Err(anyhow::anyhow!(message))
}

impl DrainOutcome {
    pub(super) fn into_result(self, limit: Duration) -> anyhow::Result<()> {
        match self {
            DrainOutcome::Completed => Ok(()),
            DrainOutcome::TimedOut { unfinished_tasks } => {
                let message = format!(
                    "shutdown drain timed out after {}s with {unfinished_tasks} background task(s) \
                     unfinished; captures they were still writing may be lost",
                    limit.as_secs()
                );
                tracing::error!("{message}");
                Err(anyhow::anyhow!(message))
            }
        }
    }
}

#[cfg(test)]
#[path = "drain_tests.rs"]
mod drain_tests;
