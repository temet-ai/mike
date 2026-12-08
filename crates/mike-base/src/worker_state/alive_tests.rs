use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeDelta, Utc};

use super::WorkerRecord;
use super::spec::{Cadence, WorkerSpec};
use crate::state_store::WriteQueue;
use crate::store::persistence::worker_leases::lease_timeout;

const MINUTE: Duration = Duration::from_secs(60);
const WEEK: Duration = Duration::from_secs(7 * 86_400);

const WEEKLY_ON_A_MINUTE_TICK: WorkerSpec =
    WorkerSpec::new("test_weekly_job", Cadence::Every(WEEK))
        .ticks_every(MINUTE)
        .role(&crate::worker_roles::JUDGE_WORKER);

fn drained(queue: &WriteQueue) -> usize {
    queue.take_due(tokio::time::Instant::now(), true).len()
}

#[test]
fn weekly_spec_on_a_minute_tick_takes_its_intervals_from_the_tick() {
    let spec = WEEKLY_ON_A_MINUTE_TICK;
    let expected = i32::try_from(lease_timeout(MINUTE).as_secs()).unwrap_or(i32::MAX);
    assert_eq!(spec.record_interval_secs(), 60);
    assert_eq!(spec.lease_timeout_secs(), Some(expected));
    assert_eq!(spec.cadence.cadence_secs(), Some(604_800));
    assert!(spec.cadence.awaited_finish());
    let row = super::record::blank_row(&spec);
    assert_eq!(row.record_interval_secs, 60);
    assert_eq!(row.lease_timeout_secs, Some(expected));
}

#[tokio::test(start_paused = true)]
async fn minute_tick_worker_writes_on_every_tick_that_lands_early() {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    let record = WorkerRecord::writing_to(WEEKLY_ON_A_MINUTE_TICK, queue.clone());
    let mut writes = 0;
    for _ in 0..5 {
        record.waiting();
        writes += drained(&queue);
        tokio::time::advance(Duration::from_millis(59_900)).await;
    }
    assert_eq!(writes, 5);
}

#[tokio::test(start_paused = true)]
async fn each_write_stamps_the_time_it_was_made() {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    let record = WorkerRecord::writing_to(WEEKLY_ON_A_MINUTE_TICK, queue.clone());
    let earlier_boot = Utc::now() - TimeDelta::days(1);
    record.held().row.updated_at = Some(earlier_boot);
    record.waiting();
    assert_eq!(drained(&queue), 1);
    let stamped = record.row().updated_at;
    assert!(stamped.is_some_and(|at| at > Utc::now() - TimeDelta::seconds(5)));
}
