use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use tokio::sync::mpsc;

use super::*;
use crate::store::persistence::project_state::refresh::generation_subscription;

fn failed() -> PersistError {
    PersistError::DataInvariant("injected read failure".to_owned())
}

fn follower() -> (Follower, ChangeFeed, CancellationToken) {
    let feed = ChangeFeed::new();
    let shutdown = CancellationToken::new();
    let follower = Follower {
        dirty: generation_subscription(&feed),
        processed: None,
        feed: feed.clone(),
        name: "projection",
        shutdown: shutdown.clone(),
    };
    (follower, feed, shutdown)
}

#[tokio::test(start_paused = true)]
async fn startup_checkpoint_avoids_reloading_unchanged_state() -> anyhow::Result<()> {
    let (mut follower, _, shutdown) = follower();
    follower.processed = Some(7);
    let calls = Arc::new(AtomicUsize::new(0));
    let applied = Arc::clone(&calls);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(follower.run(
        move || {
            let _ = tx.send(());
            async { Ok(7) }
        },
        move || {
            applied.fetch_add(1, Ordering::SeqCst);
            async { Ok(()) }
        },
    ));
    assert_eq!(rx.recv().await, Some(()));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    shutdown.cancel();
    task.await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn startup_checkpoint_reconciles_changes_without_a_notification() -> anyhow::Result<()> {
    let (mut follower, _, shutdown) = follower();
    follower.processed = Some(7);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(follower.run(
        || async { Ok(8) },
        move || {
            let _ = tx.send(());
            async { Ok(()) }
        },
    ));
    assert_eq!(rx.recv().await, Some(()));
    shutdown.cancel();
    task.await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn failed_apply_retries_without_another_notification() -> anyhow::Result<()> {
    let (follower, _, shutdown) = follower();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let attempts = Arc::clone(&calls);
    let task = tokio::spawn(follower.run(
        || async { Ok(1) },
        move || {
            let call = attempts.fetch_add(1, Ordering::SeqCst);
            let _ = tx.send(call);
            async move { if call == 0 { Err(failed()) } else { Ok(()) } }
        },
    ));
    assert_eq!(rx.recv().await, Some(0));
    tokio::time::advance(Duration::from_millis(999)).await;
    tokio::task::yield_now().await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(rx.recv().await, Some(1));
    shutdown.cancel();
    task.await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn failed_generation_read_retries_before_applying() -> anyhow::Result<()> {
    let (follower, _, shutdown) = follower();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut reads = 0;
    let task = tokio::spawn(follower.run(
        move || {
            reads += 1;
            let result = if reads == 1 { Err(failed()) } else { Ok(9) };
            async move { result }
        },
        move || {
            let _ = tx.send(());
            async { Ok(()) }
        },
    ));
    assert_eq!(rx.recv().await, Some(()));
    shutdown.cancel();
    task.await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn missed_notification_is_reconciled_despite_unrelated_wakes() -> anyhow::Result<()> {
    let (follower, feed, shutdown) = follower();
    let source = Arc::new(AtomicI64::new(1));
    let read = Arc::clone(&source);
    let apply = Arc::clone(&source);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(follower.run(
        move || {
            let generation = read.load(Ordering::SeqCst);
            async move { Ok(generation) }
        },
        move || {
            let _ = tx.send(apply.load(Ordering::SeqCst));
            async { Ok(()) }
        },
    ));
    assert_eq!(rx.recv().await, Some(1));
    source.store(2, Ordering::SeqCst);
    for _ in 0..9 {
        tokio::time::advance(Duration::from_secs(60)).await;
        feed.record(RowChangedTable::ChangeGenerations, Some("unrelated"));
        tokio::task::yield_now().await;
        assert!(rx.try_recv().is_err());
    }
    tokio::time::advance(Duration::from_secs(60)).await;
    assert_eq!(rx.recv().await, Some(2));
    shutdown.cancel();
    task.await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_change_during_apply_remains_pending() -> anyhow::Result<()> {
    let (follower, feed, shutdown) = follower();
    let source = Arc::new(AtomicI64::new(1));
    let read = Arc::clone(&source);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(follower.run(
        move || {
            let generation = read.load(Ordering::SeqCst);
            async move { Ok(generation) }
        },
        move || {
            let current = source.swap(2, Ordering::SeqCst);
            if current == 1 {
                feed.record(RowChangedTable::ChangeGenerations, Some("projection"));
            }
            let _ = tx.send(current);
            async { Ok(()) }
        },
    ));
    assert_eq!(rx.recv().await, Some(1));
    assert_eq!(rx.recv().await, Some(2));
    shutdown.cancel();
    task.await?;
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn unchanged_generation_does_not_repeat_a_reload() -> anyhow::Result<()> {
    let (follower, _, shutdown) = follower();
    let calls = Arc::new(AtomicUsize::new(0));
    let applied = Arc::clone(&calls);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(follower.run(
        move || {
            let _ = tx.send(());
            async { Ok(1) }
        },
        move || {
            applied.fetch_add(1, Ordering::SeqCst);
            async { Ok(()) }
        },
    ));
    assert_eq!(rx.recv().await, Some(()));
    tokio::time::advance(RECONCILE_EVERY).await;
    assert_eq!(rx.recv().await, Some(()));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    shutdown.cancel();
    task.await?;
    Ok(())
}

#[tokio::test]
async fn completion_records_the_generation_before_the_read() -> anyhow::Result<()> {
    let mut progress = Progress::new("projection");
    let mut read = || async { Ok(7) };
    let mut reload = || async { Err(failed()) };
    assert!(
        refresh(&mut progress, false, &mut read, &mut reload)
            .await
            .is_err()
    );
    assert_eq!(progress.processed, None);
    refresh(&mut progress, false, &mut read, &mut || async { Ok(()) }).await?;
    assert_eq!(progress.processed, Some(7));
    assert_eq!(Progress::new("projection").processed, None);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn reconnect_during_failed_apply_retries_only_the_latest_generation() -> anyhow::Result<()> {
    let (mut follower, feed, shutdown) = follower();
    follower.name = super::super::PROJECT_LOCATIONS;
    let source = Arc::new(AtomicI64::new(1));
    let read = Arc::clone(&source);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(follower.run(
        move || {
            let current = read.load(Ordering::SeqCst);
            async move { Ok(current) }
        },
        move || {
            let current = source.load(Ordering::SeqCst);
            let _ = tx.send(current);
            if current == 1 {
                feed.resync();
                for generation in 2..=4 {
                    source.store(generation, Ordering::SeqCst);
                    feed.record(
                        RowChangedTable::ChangeGenerations,
                        Some(super::super::PROJECT_LOCATIONS),
                    );
                }
            }
            async move { if current == 1 { Err(failed()) } else { Ok(()) } }
        },
    ));
    assert_eq!(rx.recv().await, Some(1));
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(rx.recv().await, Some(4));
    tokio::time::advance(RECONCILE_EVERY).await;
    shutdown.cancel();
    task.await?;
    assert_eq!(rx.recv().await, None);
    Ok(())
}
