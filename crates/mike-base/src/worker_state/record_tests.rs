use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeDelta, Utc};

use super::WorkerRecord;
use super::spec::{Cadence, DueReason, Skip, WorkerSpec, due_every, due_window_once};
use crate::state_store::WriteQueue;

const EVENT: WorkerSpec = WorkerSpec::new("test_event_worker", Cadence::Event { backstop: None });

fn drained(queue: &WriteQueue) -> usize {
    queue.take_due(tokio::time::Instant::now(), true).len()
}

#[tokio::test(start_paused = true)]
async fn toggled_off_worker_writes_every_half_record_interval() {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    let record = WorkerRecord::writing_to(EVENT, queue.clone());
    let mut writes = 0;
    for _ in 0..75 {
        record.skipped(Skip::ToggleOff);
        writes += drained(&queue);
        tokio::time::advance(Duration::from_secs(2)).await;
    }
    assert_eq!(writes, 5);
    assert_eq!(record.last_skip().as_deref(), Some("toggle_off"));
}

#[tokio::test(start_paused = true)]
async fn changed_skip_reason_writes_at_once() {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    let record = WorkerRecord::writing_to(EVENT, queue.clone());
    record.skipped(Skip::ToggleOff);
    record.skipped(Skip::LeaseHeldElsewhere);
    record.skipped(Skip::LeaseHeldElsewhere);
    assert_eq!(drained(&queue), 1);
    assert_eq!(record.last_skip().as_deref(), Some("lease_held_elsewhere"));
}

#[test]
fn record_interval_is_at_least_a_minute_and_follows_the_tick() {
    assert_eq!(EVENT.cadence.record_interval_secs(), 60);
    let window = Cadence::Window {
        tick: Duration::from_secs(600),
    };
    assert_eq!(window.record_interval_secs(), 600);
    assert_eq!(window.cadence_secs(), Some(86_400));
    assert!(window.awaited_finish());
    assert!(!Cadence::Every(Duration::from_secs(300)).awaited_finish());
    assert!(Cadence::Every(Duration::from_secs(6 * 3600)).awaited_finish());
}

#[test]
fn due_every_reads_first_ever_then_scheduled_after_the_period() {
    let now = Utc::now();
    let every = Duration::from_secs(6 * 3600);
    assert_eq!(due_every(every, None, now), Some(DueReason::FirstEver));
    assert_eq!(due_every(every, Some(now - TimeDelta::hours(1)), now), None);
    assert_eq!(
        due_every(every, Some(now - TimeDelta::hours(7)), now),
        Some(DueReason::Scheduled)
    );
}

#[test]
fn due_window_once_is_not_due_for_a_finished_window() {
    let window = Utc::now();
    assert_eq!(due_window_once(window, Some(window)), None);
    assert_eq!(
        due_window_once(window, Some(window - TimeDelta::days(1))),
        Some(DueReason::WindowOnce)
    );
}
