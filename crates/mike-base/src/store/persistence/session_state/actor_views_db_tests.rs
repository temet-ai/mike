use super::super::kind_rows::set_kind;
use super::super::test_rows::{HOUR, session};
use crate::session_state::{KindRule, Lifecycle, SessionKind};
use crate::store::persistence::project_state::fixture::Fixture;

pub(crate) async fn seed_calls(
    pool: &sqlx::PgPool,
    session_id: i64,
    calls: i64,
    outcome: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor, created_at)
         SELECT 'steerer', 'test/model', $3, $1, 'fleet_steerer', now() - interval '1 hour'
           FROM generate_series(1, $2)",
    )
    .bind(session_id)
    .bind(calls)
    .bind(outcome)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn actor_views_reads_kind_lifecycle_and_calls() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let quiet = session(pool, fx.sentinel, 30 * HOUR).await?;
    set_kind(pool, quiet, "print", "entrypoint_sdk").await?;
    seed_calls(pool, quiet, 3, "ok").await?;
    seed_calls(pool, quiet, 2, "refused_rate").await?;
    let busy = session(pool, fx.sentinel, 60).await?;

    let views = fx.handle.actor_views(&[quiet, busy, -1]).await?;
    assert_eq!(views.len(), 2);
    let quiet_view = views.iter().find(|v| v.session_id == quiet);
    let quiet_view = quiet_view.ok_or_else(|| anyhow::anyhow!("no view for the quiet session"))?;
    assert_eq!(quiet_view.kind, Some(SessionKind::Print));
    assert_eq!(quiet_view.kind_rule, Some(KindRule::EntrypointSdk));
    assert_eq!(quiet_view.lifecycle, Lifecycle::Idle);
    assert_eq!(quiet_view.calls_24h, 3);
    assert!(quiet_view.session_uuid.is_some());
    let active = views.iter().find(|v| v.session_id == busy);
    let active = active.ok_or_else(|| anyhow::anyhow!("no view for the busy session"))?;
    assert_eq!(active.lifecycle, Lifecycle::Active);
    assert_eq!(active.kind, None);
    assert_eq!(active.calls_24h, 0);
    fx.db.cleanup().await
}
