use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;

use super::hours::hour_of;
use super::{Cadence, DueReason, Ran, Skip, Trigger, WorkerRecord, WorkerSpec};
use crate::state_store::WriteQueue;

const SHORT: WorkerSpec =
    WorkerSpec::new("test_idle_worker", Cadence::Every(Duration::from_secs(2)));

fn recording(spec: WorkerSpec) -> (WorkerRecord, Arc<WriteQueue>) {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    (WorkerRecord::writing_to(spec, queue.clone()), queue)
}

fn drained(queue: &WriteQueue) -> usize {
    queue.take_due(tokio::time::Instant::now(), true).len()
}

#[tokio::test(start_paused = true)]
async fn idle_completions_repeated_within_interval_coalesce_and_keep_counts() {
    let (record, queue) = recording(SHORT);
    let mut writes = 0;
    for _ in 0..75 {
        record.ran(Ran::scheduled(true, DueReason::Scheduled)).await;
        writes += drained(&queue);
        tokio::time::advance(Duration::from_secs(2)).await;
    }
    assert_eq!(writes, 5);
    let counts = *record.held().hours.entry(hour_of(Utc::now()));
    assert_eq!((counts.runs, counts.empty_runs), (75, 75));
    assert_eq!(record.row().last_outcome.as_deref(), Some("ran_empty"));
}

#[tokio::test(start_paused = true)]
async fn idle_starts_repeated_within_interval_coalesce_and_cancel_wakes() {
    let (record, queue) = recording(SHORT);
    let mut writes = 0;
    for _ in 0..75 {
        record.started();
        writes += drained(&queue);
        record.ran(Ran::scheduled(true, DueReason::Scheduled)).await;
        writes += drained(&queue);
        assert!(record.held().run_wake.is_none());
        tokio::time::advance(Duration::from_secs(2)).await;
    }
    assert_eq!(writes, 10);
    tokio::time::advance(Duration::from_secs(60)).await;
    tokio::task::yield_now().await;
    assert_eq!(drained(&queue), 0);
}

#[tokio::test(start_paused = true)]
async fn suppressed_start_still_running_at_deadline_publishes_running_state() {
    let (record, queue) = recording(SHORT);
    record.ran(Ran::scheduled(true, DueReason::Scheduled)).await;
    assert_eq!(drained(&queue), 1);
    record.started();
    assert_eq!(drained(&queue), 0);
    tokio::time::advance(Duration::from_secs(30)).await;
    tokio::task::yield_now().await;
    assert_eq!(drained(&queue), 1);
    assert_eq!(record.row().last_outcome.as_deref(), Some("started"));
    assert!(record.held().run_wake.is_none());
    record.ran(Ran::scheduled(true, DueReason::Scheduled)).await;
    assert_eq!(drained(&queue), 1);
}

#[tokio::test(start_paused = true)]
async fn meaningful_finishes_within_interval_publish_every_result() {
    let (record, queue) = recording(SHORT);
    for _ in 0..3 {
        record
            .ran(Ran::scheduled(false, DueReason::Scheduled))
            .await;
        assert_eq!(drained(&queue), 1);
    }
    for error in ["first failure", "different failure", "different failure"] {
        record
            .failed(error, Ran::scheduled(true, DueReason::Scheduled))
            .await;
        assert_eq!(drained(&queue), 1);
        assert_eq!(record.row().last_error.as_deref(), Some(error));
    }
    record.ran(Ran::scheduled(true, DueReason::Scheduled)).await;
    assert_eq!(drained(&queue), 1);
    assert_eq!(record.row().last_error, None);
    record.skipped(Skip::ToggleOff);
    assert_eq!(drained(&queue), 1);
}

#[tokio::test(start_paused = true)]
async fn explicit_empty_runs_within_interval_publish_every_checkpoint() {
    let (record, queue) = recording(SHORT);
    let window = Utc::now();
    for ran in [
        Ran::scheduled(true, DueReason::FirstEver),
        Ran::scheduled(true, DueReason::FirstEver),
        Ran::scheduled(true, DueReason::CatchUp),
        Ran {
            trigger: Trigger::Manual,
            ..Ran::scheduled(true, DueReason::Manual)
        },
        Ran {
            window_start: Some(window),
            ..Ran::scheduled(true, DueReason::Scheduled)
        },
    ] {
        record.ran(ran).await;
        assert_eq!(drained(&queue), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn long_cadence_empty_runs_publish_starts_and_completions_immediately() {
    let spec = WorkerSpec::new(
        "test_idle_weekly",
        Cadence::Every(Duration::from_secs(604_800)),
    )
    .ticks_every(Duration::from_secs(2));
    let (record, queue) = recording(spec);
    for _ in 0..3 {
        record.started();
        assert_eq!(drained(&queue), 1);
        record.ran(Ran::scheduled(true, DueReason::Scheduled)).await;
        assert_eq!(drained(&queue), 1);
        assert!(record.held().run_wake.is_none());
    }
}
