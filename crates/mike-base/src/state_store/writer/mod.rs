mod split;

use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::queue::{BATCH_KEYS, Pending, Retry, WriteQueue};
use super::rows::{RowKey, RowValue, Table};
use crate::store::persistence::PersistError;

pub use split::{Failure, classify};

pub const TICK: Duration = Duration::from_millis(250);
pub const GIVE_UP_AFTER: Duration = Duration::from_secs(30 * 60);
pub const FIRST_RETRY: Duration = Duration::from_secs(1);
pub const MAX_RETRY: Duration = Duration::from_secs(60);
pub const SHUTDOWN_DEADLINE: Duration = Duration::from_secs(5);

pub trait StateSink: Send + Sync {
    fn write<'a>(
        &'a self,
        table: Table,
        rows: &'a [(RowKey, RowValue)],
    ) -> BoxFuture<'a, Result<(), PersistError>>;
}

pub async fn run(
    queue: Arc<WriteQueue>,
    sink: Arc<dyn StateSink>,
    cancel: CancellationToken,
) -> usize {
    queue.set_accepting(true);
    loop {
        tokio::select! {
            () = cancel.cancelled() => break,
            () = tokio::time::sleep(TICK) => {}
            () = queue.notified() => {}
        }
        flush_once(&queue, sink.as_ref(), false).await;
        super::session::session_memos().drop_expired(chrono::Utc::now());
    }
    flush_at_shutdown(&queue, sink.as_ref()).await
}

pub async fn flush_at_shutdown(queue: &WriteQueue, sink: &dyn StateSink) -> usize {
    let deadline = Instant::now() + SHUTDOWN_DEADLINE;
    while !queue.is_empty() && Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if tokio::time::timeout(remaining, flush_once(queue, sink, true))
            .await
            .is_err()
        {
            break;
        }
        if !queue.is_empty() {
            tokio::time::sleep(TICK.min(deadline.saturating_duration_since(Instant::now()))).await;
        }
    }
    queue.stop();
    let unsaved = queue.take_due(Instant::now(), true);
    for (key, _) in &unsaved {
        super::health::note_gave_up(key, "not saved before shutdown");
    }
    unsaved.len()
}

pub async fn flush_once(queue: &WriteQueue, sink: &dyn StateSink, all: bool) {
    let now = Instant::now();
    let due = queue.take_due(now, all);
    let mut start = 0;
    while start < due.len() {
        let table = due[start].0.table();
        let end = due[start..]
            .iter()
            .position(|(key, _)| key.table() != table)
            .map_or(due.len(), |offset| start + offset)
            .min(start + BATCH_KEYS);
        let outcome = split::write_halving(sink, table, &due[start..end]).await;
        settle(queue, outcome, now);
        start = end;
    }
}

fn settle(queue: &WriteQueue, outcome: split::Outcome, now: Instant) {
    for (key, pending, reason) in outcome.transient {
        retry_or_give_up(queue, key, pending, &reason, now);
    }
    for (key, pending, reason) in outcome.refused {
        if key.retry_when_refused() {
            retry_or_give_up(queue, key, pending, &reason, now);
        } else {
            super::health::note_gave_up(&key, &reason);
        }
    }
}

fn retry_or_give_up(
    queue: &WriteQueue,
    key: RowKey,
    mut pending: Pending,
    reason: &str,
    now: Instant,
) {
    let retry = match pending.retry {
        None => Retry {
            failing_since: now,
            next_at: now + FIRST_RETRY,
            delay: FIRST_RETRY,
        },
        Some(retry) => {
            let delay = (retry.delay * 2).min(MAX_RETRY);
            Retry {
                failing_since: retry.failing_since,
                next_at: now + delay,
                delay,
            }
        }
    };
    if now.duration_since(retry.failing_since) >= GIVE_UP_AFTER {
        super::health::note_gave_up(&key, reason);
        return;
    }
    tracing::warn!(
        table = key.table().name(),
        reason,
        "a state write did not land yet; retrying"
    );
    pending.retry = Some(retry);
    queue.requeue(key, pending);
}
