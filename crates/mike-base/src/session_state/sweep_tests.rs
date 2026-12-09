use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio_util::sync::CancellationToken;

use super::*;
use crate::change_feed::ChangeFeed;
use crate::store::models::RowChangedTable;

async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn registration_changes_do_not_run_sweep() {
    let passes = Arc::new(AtomicUsize::new(0));
    let shutdown = CancellationToken::new();
    let counted = passes.clone();
    let loop_shutdown = shutdown.clone();
    let task = tokio::spawn(async move {
        drive(PASS_EVERY, loop_shutdown, || {
            counted.fetch_add(1, Ordering::SeqCst);
            std::future::ready(())
        })
        .await;
    });
    settle().await;
    assert_eq!(passes.load(Ordering::SeqCst), 1, "one pass at boot");

    let feed = ChangeFeed::new();
    for minute in 1..60 {
        feed.record(RowChangedTable::WorkspaceSessionRegistrations, None);
        tokio::time::advance(Duration::from_secs(60)).await;
        settle().await;
        assert_eq!(
            passes.load(Ordering::SeqCst),
            1,
            "registration change at minute {minute} ran no pass"
        );
    }

    tokio::time::advance(Duration::from_secs(60)).await;
    settle().await;
    assert_eq!(passes.load(Ordering::SeqCst), 2, "the hourly tick runs one");
    shutdown.cancel();
    let _ = task.await;
}

#[test]
fn worker_holds_session_lifecycle_role_hourly() {
    assert_eq!(WORKER.role.map(|role| role.name), Some("session_lifecycle"));
    assert_eq!(WORKER.loop_tick(), Some(PASS_EVERY));
    assert!(crate::worker_roles::spec("session_lifecycle").is_some());
}
