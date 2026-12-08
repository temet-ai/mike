use super::test_rows::{
    HOUR, lifecycle, pre_a_reregistration, register, session, shift_back,
};
use crate::session_state::EndReason;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;

async fn end(handle: &PersistHandle, session_id: i64, reason: EndReason) -> anyhow::Result<bool> {
    let mut tx = handle.pool().begin().await?;
    let ended = PersistHandle::end_session(&mut tx, session_id, reason).await?;
    tx.commit().await?;
    Ok(ended)
}

async fn released_then_reregistered(fx: &Fixture) -> anyhow::Result<i64> {
    let session = uuid::Uuid::new_v4();
    let id = register(&fx.handle, session).await?;
    fx.handle.end_workspace_registration(session, None).await?;
    assert_eq!(
        lifecycle(fx.handle.pool(), id).await?,
        ("ended".to_owned(), Some("released".to_owned()))
    );
    pre_a_reregistration(fx.handle.pool(), id).await?;
    let reopened = lifecycle(fx.handle.pool(), id).await?;
    assert!(
        matches!(reopened.0.as_str(), "active" | "open"),
        "{reopened:?}"
    );
    Ok(id)
}

#[tokio::test]
async fn end_session_first_reason_wins() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let id = session(fx.handle.pool(), fx.sentinel, 30).await?;
    assert!(end(&fx.handle, id, EndReason::Killed).await?);
    assert!(!end(&fx.handle, id, EndReason::LaunchClosed).await?);
    assert_eq!(
        lifecycle(fx.handle.pool(), id).await?,
        ("ended".to_owned(), Some("killed".to_owned()))
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn end_after_pre_a_reregistration_ends_again() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let killed = released_then_reregistered(&fx).await?;
    assert!(end(&fx.handle, killed, EndReason::Killed).await?);
    assert_eq!(
        lifecycle(fx.handle.pool(), killed).await?,
        ("ended".to_owned(), Some("killed".to_owned()))
    );

    let lapsed = released_then_reregistered(&fx).await?;
    shift_back(fx.handle.pool(), lapsed, 25 * HOUR).await?;
    fx.handle.end_lapsed_sessions().await?;
    assert_eq!(
        lifecycle(fx.handle.pool(), lapsed).await?,
        ("ended".to_owned(), Some("lapsed".to_owned()))
    );
    let candidates: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions.session_lifecycle
          WHERE session_id = $1 AND ended_at IS NULL",
    )
    .bind(lapsed)
    .fetch_one(fx.handle.pool())
    .await?;
    assert_eq!(candidates, 0, "the next pass finds no candidate");
    fx.db.cleanup().await
}

#[tokio::test]
async fn lapse_then_later_release_keeps_lapsed_reason() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = uuid::Uuid::new_v4();
    let id = register(&fx.handle, session).await?;
    shift_back(fx.handle.pool(), id, 25 * HOUR).await?;
    fx.handle.end_lapsed_sessions().await?;
    let lapsed = lifecycle(fx.handle.pool(), id).await?;
    assert_eq!(lapsed, ("ended".to_owned(), Some("lapsed".to_owned())));
    sqlx::query(
        "UPDATE workspace.session_registrations
            SET released_at = now() + interval '1 second', reaped_at = now()
          WHERE session_id = $1",
    )
    .bind(id)
    .execute(fx.handle.pool())
    .await?;
    assert_eq!(lifecycle(fx.handle.pool(), id).await?, lapsed);
    fx.db.cleanup().await
}

#[tokio::test]
async fn end_at_activity_stamped_ahead_reads_ended() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let id = session(fx.handle.pool(), fx.sentinel, 0).await?;
    sqlx::query("UPDATE sessions.sessions SET last_seen = now() + interval '2 seconds' WHERE id = $1")
        .bind(id)
        .execute(fx.handle.pool())
        .await?;
    assert!(end(&fx.handle, id, EndReason::Killed).await?);
    assert_eq!(lifecycle(fx.handle.pool(), id).await?.0, "ended");
    fx.db.cleanup().await
}

#[tokio::test]
async fn end_session_overlapping_writers_keep_first_reason() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let id = released_then_reregistered(&fx).await?;

    let mut first = fx.handle.pool().begin().await?;
    assert!(PersistHandle::end_session(&mut first, id, EndReason::Killed).await?);

    let pool = fx.handle.pool().clone();
    let (pid_tx, pid_rx) = tokio::sync::oneshot::channel::<i32>();
    let second = tokio::spawn(async move {
        let mut tx = pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *tx)
            .await?;
        let _ = pid_tx.send(pid);
        let ended = PersistHandle::end_sessions(&mut tx, &[(id, EndReason::Lapsed)]).await?;
        tx.commit().await?;
        anyhow::Ok(ended.len())
    });
    let pid = pid_rx.await?;
    wait_until_blocked(&fx, pid).await?;
    first.commit().await?;

    assert_eq!(second.await??, 0);
    assert_eq!(
        lifecycle(fx.handle.pool(), id).await?,
        ("ended".to_owned(), Some("killed".to_owned()))
    );
    fx.db.cleanup().await
}

async fn wait_until_blocked(fx: &Fixture, pid: i32) -> anyhow::Result<()> {
    for _ in 0..500 {
        let waiting: Option<String> =
            sqlx::query_scalar("SELECT wait_event_type FROM pg_stat_activity WHERE pid = $1")
                .bind(pid)
                .fetch_optional(fx.handle.pool())
                .await?
                .flatten();
        if waiting.as_deref() == Some("Lock") {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    anyhow::bail!("the second writer never waited on the session row lock")
}
