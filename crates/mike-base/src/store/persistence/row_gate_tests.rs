use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;

use super::RowState;
use crate::store::models::RequestId;
use crate::store::persistence::PersistHandle;

fn recording_write(seen: Arc<Mutex<Vec<i64>>>) -> super::RowWrite {
    Box::new(move |_handle, row_id| {
        Box::pin(async move {
            seen.lock().await.push(row_id);
        })
    })
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn after_request_row_while_held_runs_once_row_is_written() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let key = RequestId::from_raw(752_001);
    let seen = Arc::new(Mutex::new(Vec::new()));
    handle.hold_request_row(key);

    handle.after_request_row(key, recording_write(seen.clone()));
    settle().await;
    assert!(seen.lock().await.is_empty());

    handle.request_row_written(key, 752_001).await;
    settle().await;
    assert_eq!(*seen.lock().await, vec![752_001]);
    assert!(!handle.request_row_pending(key));
    Ok(())
}

#[tokio::test]
async fn after_request_row_for_fallback_key_runs_with_the_written_row_id() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let key = RequestId::fallback();
    let seen = Arc::new(Mutex::new(Vec::new()));
    handle.hold_request_row(key);
    handle.after_request_row(key, recording_write(seen.clone()));

    handle.request_row_written(key, 752_101).await;
    settle().await;
    assert_eq!(*seen.lock().await, vec![752_101]);
    Ok(())
}

#[tokio::test]
async fn after_request_row_not_held_runs_at_once() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let seen = Arc::new(Mutex::new(Vec::new()));
    handle.after_request_row(RequestId::from_raw(752_201), recording_write(seen.clone()));
    settle().await;
    assert_eq!(*seen.lock().await, vec![752_201]);
    Ok(())
}

#[tokio::test]
async fn abandoned_row_drops_its_queued_writes() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let key = RequestId::from_raw(752_301);
    let seen = Arc::new(Mutex::new(Vec::new()));
    handle.hold_request_row(key);
    handle.after_request_row(key, recording_write(seen.clone()));

    handle.request_row_abandoned(key);
    settle().await;
    assert!(seen.lock().await.is_empty());
    assert!(!handle.request_row_pending(key));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn wait_for_request_row_reports_pending_after_the_wait() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let key = RequestId::from_raw(752_401);
    handle.hold_request_row(key);
    let state = handle
        .wait_for_request_row(key, Duration::from_secs(5))
        .await;
    assert_eq!(state, RowState::Pending);
    Ok(())
}

#[tokio::test]
async fn wait_for_request_row_returns_the_written_row() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let key = RequestId::from_raw(752_501);
    handle.hold_request_row(key);
    let waiter = {
        let handle = handle.clone();
        tokio::spawn(async move {
            handle
                .wait_for_request_row(key, Duration::from_secs(30))
                .await
        })
    };
    settle().await;
    handle.request_row_written(key, 752_501).await;
    assert_eq!(waiter.await?, RowState::Written(752_501));
    Ok(())
}

#[tokio::test]
async fn wait_for_request_row_held_for_dispatch_returns_at_once() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let key = RequestId::from_raw(752_601);
    handle.hold_request_row(key);
    handle.mark_held_for_dispatch(key, true);
    let state = handle
        .wait_for_request_row(key, Duration::from_secs(30))
        .await;
    assert_eq!(state, RowState::HeldForDispatch);
    assert_eq!(
        handle
            .wait_for_request_row(RequestId::from_raw(752_602), Duration::from_secs(30))
            .await,
        RowState::NotHeld
    );
    Ok(())
}
