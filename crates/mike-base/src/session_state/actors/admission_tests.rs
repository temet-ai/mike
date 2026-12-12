use super::*;
use crate::session_state::SessionKind;
use crate::store::persistence::project_state::fixture::Fixture;

static LIVE: Policy = Policy::new("text_origin", super::super::PEOPLE).skipping_ended();

#[test]
fn missing_cache_waits_for_state() {
    let session_id = -9_773;
    forget(session_id);
    assert_eq!(
        decide_cached(None, &LIVE, session_id),
        Decision::Skip(Skip::StateUnavailable)
    );
    assert_eq!(
        Screen::default().decision(session_id),
        Decision::Skip(Skip::StateUnavailable)
    );
}

async fn session(fx: &Fixture, kind: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, kind, kind_rule, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, $2, 'entrypoint_cli', now(), now()) RETURNING id",
    )
    .bind(fx.sentinel)
    .bind(kind)
    .fetch_one(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn current_policy_rejects_cold_and_stale_noninteractive_views() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    for kind in ["print", "ask_kit"] {
        let id = session(&fx, kind).await?;
        forget(id);
        assert_eq!(
            decide_current(&fx.handle, &LIVE, id).await,
            Decision::Skip(Skip::Kind)
        );
        remember([SessionView {
            kind: Some(SessionKind::Interactive),
            ..SessionView::unknown(id)
        }]);
        assert_eq!(
            decide_current(&fx.handle, &LIVE, id).await,
            Decision::Skip(Skip::Kind)
        );
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn current_policy_observes_end_and_explicit_history_policy() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let id = session(&fx, "interactive").await?;
    assert_eq!(decide_current(&fx.handle, &LIVE, id).await, Decision::Act);
    sqlx::query(
        "UPDATE sessions.sessions SET ended_at = now(), ended_reason = 'released' WHERE id = $1",
    )
    .bind(id)
    .execute(fx.handle.pool())
    .await?;
    assert_eq!(
        decide_current(&fx.handle, &LIVE, id).await,
        Decision::Skip(Skip::Ended)
    );
    let history = Policy::new("rejudge", super::super::EVERY_KIND).uncounted();
    assert_eq!(
        decide_current(&fx.handle, &history, id).await,
        Decision::Act
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn state_read_failure_does_not_reuse_permitted_view() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let id = session(&fx, "interactive").await?;
    assert_eq!(decide_current(&fx.handle, &LIVE, id).await, Decision::Act);
    fx.handle.pool().close().await;
    assert_eq!(
        decide_current(&fx.handle, &LIVE, id).await,
        Decision::Skip(Skip::StateUnavailable)
    );
    assert!(cached(id).is_none());
    fx.db.cleanup().await
}
