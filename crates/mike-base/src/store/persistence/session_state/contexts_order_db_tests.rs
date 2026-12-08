use chrono::Duration;
use uuid::Uuid;

use super::{at, base, event, request, rows, sighting};
use crate::session_state::contexts::{ClientCause, Reporter};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::session_state::test_rows::session;

struct Two {
    session_id: i64,
    roots: [i64; 2],
    b: chrono::DateTime<chrono::Utc>,
}

async fn two_compactions(fx: &Fixture) -> anyhow::Result<Two> {
    let b = base();
    let pool = fx.handle.pool();
    let session_id = session(pool, fx.sentinel, 0).await?;
    request(pool, session_id, "primary", None, Some(at(b, 0, 0))).await?;
    let first = request(pool, session_id, "primary", None, Some(at(b, 3, 0))).await?;
    let second = request(pool, session_id, "primary", None, None).await?;
    Ok(Two {
        session_id,
        roots: [first, second],
        b,
    })
}

async fn sight_both(handle: &PersistHandle, two: &Two) -> anyhow::Result<()> {
    let b = two.b;
    handle
        .record_proxy_compaction(two.session_id, sighting(1, two.roots[0], at(b, 2, 0)))
        .await?;
    handle
        .record_proxy_compaction(two.session_id, sighting(2, two.roots[1], at(b, 6, 0)))
        .await?;
    Ok(())
}

async fn report_reversed(handle: &PersistHandle, two: &Two) -> anyhow::Result<()> {
    let (b, session_id) = (two.b, two.session_id);
    handle
        .record_context_start(
            session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            event(Uuid::new_v4(), at(b, 5, 30_000)),
        )
        .await?;
    handle
        .record_context_start(
            session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            event(Uuid::new_v4(), at(b, 1, 30_000)),
        )
        .await?;
    Ok(())
}

async fn assert_each_confirms_its_own(fx: &Fixture, two: &Two) -> anyhow::Result<()> {
    let b = two.b;
    let found = rows(fx.handle.pool(), two.session_id).await?;
    let confirmed: Vec<_> = found
        .iter()
        .map(|row| (row.root, row.client_reported_at))
        .collect();
    assert_eq!(
        confirmed,
        vec![
            (Some(two.roots[0]), Some(at(b, 1, 30_000))),
            (Some(two.roots[1]), Some(at(b, 5, 30_000)))
        ]
    );
    Ok(())
}

#[tokio::test]
async fn two_close_compactions_reverse_order_reports_confirm_own_rows() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let after = two_compactions(&fx).await?;
    sight_both(&fx.handle, &after).await?;
    report_reversed(&fx.handle, &after).await?;
    assert_each_confirms_its_own(&fx, &after).await?;

    let before = two_compactions(&fx).await?;
    report_reversed(&fx.handle, &before).await?;
    sight_both(&fx.handle, &before).await?;
    assert_each_confirms_its_own(&fx, &before).await?;
    fx.db.cleanup().await
}

#[tokio::test]
async fn older_clear_arriving_last_is_not_current() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let two = two_compactions(&fx).await?;
    sight_both(&fx.handle, &two).await?;
    let current = fx
        .handle
        .record_context_start(
            two.session_id,
            ClientCause::Cleared,
            Reporter::Tether,
            event(Uuid::new_v4(), at(two.b, 1, 0)),
        )
        .await?;
    assert_eq!(
        current.and_then(|row| row.summary_sha256),
        Some(vec![2u8; 32])
    );
    assert_eq!(rows(fx.handle.pool(), two.session_id).await?.len(), 3);
    fx.db.cleanup().await
}

async fn report_after_sighting(fx: &Fixture, late_by_ms: i64) -> anyhow::Result<usize> {
    let b = base();
    let pool = fx.handle.pool();
    let session_id = session(pool, fx.sentinel, 0).await?;
    request(pool, session_id, "primary", None, Some(at(b, 0, 0))).await?;
    let root = request(pool, session_id, "primary", None, None).await?;
    fx.handle
        .record_proxy_compaction(session_id, sighting(1, root, at(b, 2, 0)))
        .await?;
    fx.handle
        .record_context_start(
            session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            event(Uuid::new_v4(), at(b, 2, late_by_ms)),
        )
        .await?;
    Ok(rows(pool, session_id).await?.len())
}

#[tokio::test]
async fn client_clock_ahead_by_800ms_matches() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    assert_eq!(report_after_sighting(&fx, 800).await?, 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn client_clock_off_by_30s_stays_its_own_row() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    assert_eq!(report_after_sighting(&fx, 30_000).await?, 2);
    fx.db.cleanup().await
}

#[tokio::test]
async fn proxy_row_begins_at_previous_completed_request() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let b = base();
    let pool = fx.handle.pool();
    let session_id = session(pool, fx.sentinel, 0).await?;
    request(pool, session_id, "primary", None, Some(at(b, 0, 0))).await?;
    let root = request(pool, session_id, "primary", None, None).await?;
    fx.handle
        .record_proxy_compaction(session_id, sighting(1, root, at(b, 2, 0)))
        .await?;
    assert_eq!(rows(pool, session_id).await?[0].began_at, at(b, 0, 0));
    fx.db.cleanup().await
}

#[tokio::test]
async fn proxy_row_prev_ignores_subagent_request() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let b = base();
    let pool = fx.handle.pool();
    let session_id = session(pool, fx.sentinel, 0).await?;
    request(pool, session_id, "primary", None, Some(at(b, 0, 0))).await?;
    request(pool, session_id, "subagent", None, Some(at(b, 1, 0))).await?;
    request(
        pool,
        session_id,
        "primary",
        Some("agent-1"),
        Some(at(b, 1, 10_000)),
    )
    .await?;
    let root = request(pool, session_id, "primary", None, None).await?;
    fx.handle
        .record_proxy_compaction(session_id, sighting(1, root, at(b, 2, 0)))
        .await?;
    assert_eq!(rows(pool, session_id).await?[0].began_at, at(b, 0, 0));
    fx.db.cleanup().await
}

#[tokio::test]
async fn proxy_row_without_earlier_request_begins_at_first_seen() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let session_id = session(pool, fx.sentinel, 0).await?;
    let root = request(pool, session_id, "primary", None, None).await?;
    fx.handle
        .record_proxy_compaction(
            session_id,
            sighting(1, root, base() + Duration::minutes(119)),
        )
        .await?;
    let first_seen: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT first_seen FROM sessions.sessions WHERE id = $1")
            .bind(session_id)
            .fetch_one(pool)
            .await?;
    assert_eq!(rows(pool, session_id).await?[0].began_at, first_seen);
    fx.db.cleanup().await
}

#[tokio::test]
async fn concurrent_reporters_make_one_row() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let b = base();
    let pool = fx.handle.pool();
    let session_id = session(pool, fx.sentinel, 0).await?;
    request(pool, session_id, "primary", None, Some(at(b, 0, 0))).await?;
    let root = request(pool, session_id, "primary", None, None).await?;
    let (proxy, client) = tokio::join!(
        fx.handle
            .record_proxy_compaction(session_id, sighting(1, root, at(b, 2, 0))),
        fx.handle.record_context_start(
            session_id,
            ClientCause::Compacted,
            Reporter::Tether,
            event(Uuid::new_v4(), at(b, 1, 0))
        )
    );
    proxy?;
    client?;
    assert_eq!(rows(pool, session_id).await?.len(), 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn session_context_reports_rejects_first() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let session_id = session(pool, fx.sentinel, 0).await?;
    let refused = sqlx::query(
        "INSERT INTO state.session_context_reports (session_id, event_id, cause, at, reporter)
         VALUES ($1, $2, 'first', now(), 'tether')",
    )
    .bind(session_id)
    .bind(Uuid::new_v4())
    .execute(pool)
    .await;
    assert!(refused.is_err());
    fx.db.cleanup().await
}
