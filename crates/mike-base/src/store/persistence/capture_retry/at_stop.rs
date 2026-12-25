use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::ledger;

const PAUSE_WHILE_STOPPING: Duration = Duration::from_secs(1);

static STOPPING: LazyLock<CancellationToken> = LazyLock::new(CancellationToken::new);
static RETRIES: LazyLock<TaskTracker> = LazyLock::new(TaskTracker::new);
static GIVEN_UP_WHILE_STOPPING: AtomicUsize = AtomicUsize::new(0);

pub fn hurry_retries_at_stop() {
    STOPPING.cancel();
    RETRIES.close();
}

pub(super) fn note_given_up() {
    if STOPPING.is_cancelled() {
        GIVEN_UP_WHILE_STOPPING.fetch_add(1, Ordering::AcqRel);
    }
}

pub async fn retries_lost_at_stop(limit: Duration) -> usize {
    let waiting = match tokio::time::timeout(limit, RETRIES.wait()).await {
        Ok(()) => 0,
        Err(_) => RETRIES.len(),
    };
    if waiting > 0 {
        for capture in ledger::health().waiting {
            tracing::error!(
                session_id = %capture.session_id,
                request_at = %capture.request_at,
                reason = capture.reason,
                "mike stopped before this request could be recorded; it is lost"
            );
        }
    }
    waiting + GIVEN_UP_WHILE_STOPPING.load(Ordering::Acquire)
}

pub(super) fn spawn_retry(retry: impl Future<Output = ()> + Send + 'static) {
    crate::observability::spans::spawn_detached(RETRIES.track_future(retry));
}

pub(super) async fn pause_before_retry(delay: Duration) {
    if STOPPING.is_cancelled() {
        tokio::time::sleep(PAUSE_WHILE_STOPPING.min(delay)).await;
        return;
    }
    tokio::select! {
        () = tokio::time::sleep(delay) => {}
        () = STOPPING.cancelled() => {}
    }
}
