use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::{Cadence, DueReason, Ran, Refusal, RunResult, Skip, WorkerRecord, WorkerSpec};
use crate::state_store::WriteQueue;

const WORKER: WorkerSpec =
    WorkerSpec::new("test_result_worker", Cadence::Every(Duration::from_secs(2)));

fn recording() -> (WorkerRecord, Arc<WriteQueue>) {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    (WorkerRecord::writing_to(WORKER, queue.clone()), queue)
}

fn drained(queue: &WriteQueue) -> usize {
    queue.take_due(tokio::time::Instant::now(), true).len()
}

fn idle() -> Ran {
    Ran::scheduled(true, DueReason::Scheduled)
}

#[tokio::test(start_paused = true)]
async fn quiet_results_are_written_as_often_as_before() {
    let (record, queue) = recording();
    let mut writes = 0;
    for pass in 0..75 {
        let quiet = RunResult {
            counts: json!({"pass": pass}),
            ..RunResult::default()
        };
        record.ran_with(quiet, idle()).await;
        writes += drained(&queue);
        tokio::time::advance(Duration::from_secs(2)).await;
    }
    assert_eq!(writes, 5);
    let counts = record.counts_for_tests();
    assert_eq!((counts.runs, counts.empty_runs), (75, 75));
    let changed = RunResult {
        reason: Some("nothing_stored".to_owned()),
        ..RunResult::default()
    };
    record.ran_with(changed, idle()).await;
    assert_eq!(drained(&queue), 1);
}

#[tokio::test(start_paused = true)]
async fn useful_time_moves_only_with_a_useful_result() {
    let (record, _queue) = recording();
    let ran = || Ran::scheduled(false, DueReason::Scheduled);
    record.ran_with(RunResult::default(), ran()).await;
    assert_eq!(record.row().last_useful_at, None);
    let partial = RunResult {
        useful: true,
        error: Some("the database went away".to_owned()),
        ..RunResult::default()
    };
    record.ran_with(partial, ran()).await;
    let row = record.row();
    assert_eq!(row.last_outcome.as_deref(), Some("ran"));
    assert_eq!(row.last_error.as_deref(), Some("the database went away"));
    let stored_at = row.last_useful_at;
    assert!(stored_at.is_some());
    let failed = RunResult {
        error: Some("no rows could be read".to_owned()),
        ..RunResult::default()
    };
    record.ran_with(failed, ran()).await;
    let row = record.row();
    assert_eq!(row.last_outcome.as_deref(), Some("failed"));
    assert_eq!(row.last_useful_at, stored_at);
    assert_eq!(record.counts_for_tests().failures, 1);
}

#[tokio::test(start_paused = true)]
async fn refusal_words_leave_with_the_skip_they_explain() {
    let (record, queue) = recording();
    let refusal = Refusal::cannot_serve("the embedder: connection refused");
    record.refused(refusal.clone());
    assert_eq!(drained(&queue), 1);
    assert_eq!(record.last_refusal(), Some(refusal));
    record.refused(Refusal::cannot_serve("the embedder: timed out"));
    assert_eq!(
        drained(&queue),
        0,
        "new words alone are not written at once"
    );
    for clear in [
        (|record: &WorkerRecord| record.skipped(Skip::Idle)) as fn(&WorkerRecord),
        WorkerRecord::waiting,
        WorkerRecord::started,
    ] {
        record.refused(Refusal::cannot_serve("the embedder: timed out"));
        clear(&record);
        assert_eq!(record.row().skip_detail, None);
    }
    record.refused(Refusal::cannot_serve("the embedder: timed out"));
    record.ran(idle()).await;
    assert_eq!(record.last_refusal(), None);
}
