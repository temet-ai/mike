use crate::store::persistence::runtime_repo::RuntimePersist as _;
use chrono::Duration;
use sqlx::PgPool;
use uuid::Uuid;

use super::tests_observation_support::{fixture, observation};
use super::{ObservationApplyOutcome, ObservationLimits};
use crate::runtime::{SessionLifecycle, SessionObservation, UsageSnapshot};

const BACKFILL: &str = include_str!(
    "../../../../../mike-base/src/store/persistence/migrations/20261213100011_sessions_codex_facts_backfill.sql"
);

#[derive(Debug, PartialEq, Eq, sqlx::FromRow)]
struct SessionFacts {
    client: Option<String>,
    client_version: Option<String>,
    model: Option<String>,
    context_window: Option<i32>,
    kind: Option<String>,
    kind_rule: Option<String>,
}

fn facts(version: Option<&str>, model: &str, window: Option<i32>) -> SessionFacts {
    SessionFacts {
        client: Some("third-fixture".into()),
        client_version: version.map(str::to_owned),
        model: Some(model.into()),
        context_window: window,
        kind: Some("print".into()),
        kind_rule: Some("path".into()),
    }
}

async fn session_facts(pool: &PgPool, session: i64) -> anyhow::Result<SessionFacts> {
    Ok(sqlx::query_as(
        "SELECT client, client_version, model, context_window, kind, kind_rule
           FROM sessions.sessions WHERE id = $1",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

async fn row_version(pool: &PgPool, session: i64) -> anyhow::Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT xmin::text || ':' || ctid::text FROM sessions.sessions WHERE id = $1",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

async fn lifecycle(pool: &PgPool, session: i64) -> anyhow::Result<(String, Option<String>)> {
    Ok(sqlx::query_as(
        "SELECT lifecycle, ended_reason FROM sessions.session_lifecycle WHERE session_id = $1",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

fn usage(window: Option<i64>) -> Option<UsageSnapshot> {
    Some(UsageSnapshot {
        scope: "thread".into(),
        basis: "provider_cumulative".into(),
        input_tokens: Some(10),
        context_window: window,
        ..Default::default()
    })
}

fn managed(session: Uuid, window: i64) -> anyhow::Result<SessionObservation> {
    let mut o = observation(session)?;
    o.usage = usage(Some(window));
    Ok(o)
}

fn later(o: &SessionObservation, seconds: i64) -> SessionObservation {
    let mut next = o.clone();
    next.observation_id = Uuid::new_v4();
    next.observed_at += Duration::seconds(seconds);
    next
}

#[tokio::test]
async fn managed_observation_copies_window_model_and_version() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let o = managed(f.session, 200_000)?;
    assert_eq!(
        f.handle.runtime().apply_session_observation(&o).await?,
        ObservationApplyOutcome::Applied
    );
    assert_eq!(
        session_facts(f.handle.pool(), f.session_db).await?,
        facts(Some("1"), "actual-model", Some(200_000))
    );
    f.cleanup().await
}

#[tokio::test]
async fn versionless_observation_keeps_admitted_version_and_reported_window() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let pool = f.handle.pool();
    sqlx::query("UPDATE sessions.sessions SET client_version = '0.9.0' WHERE id = $1")
        .bind(f.session_db)
        .execute(pool)
        .await?;
    let mut o = managed(f.session, 200_000)?;
    o.source.version = None;
    f.handle.runtime().apply_session_observation(&o).await?;
    let mut wire = later(&o, 5);
    wire.usage = usage(None);
    f.handle.runtime().apply_session_observation(&wire).await?;
    let ledger = f
        .handle
        .runtime()
        .session_observations(&[f.session])
        .await?;
    assert_eq!(ledger[0].context_window, None);
    assert_eq!(
        session_facts(pool, f.session_db).await?,
        facts(Some("0.9.0"), "actual-model", Some(200_000))
    );
    f.cleanup().await
}

#[tokio::test]
async fn unchanged_observation_writes_no_session_row_version() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let pool = f.handle.pool();
    let o = managed(f.session, 200_000)?;
    f.handle.runtime().apply_session_observation(&o).await?;
    let before = row_version(pool, f.session_db).await?;
    let again = later(&o, 0);
    assert_eq!(
        f.handle.runtime().apply_session_observation(&again).await?,
        ObservationApplyOutcome::Applied
    );
    assert_eq!(row_version(pool, f.session_db).await?, before);
    f.cleanup().await
}

#[tokio::test]
async fn older_observation_replay_copies_nothing_older() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let o = managed(f.session, 200_000)?;
    f.handle.runtime().apply_session_observation(&o).await?;
    let mut older = later(&o, -30);
    older.source.version = Some("0".into());
    older.observed_model = Some("older-model".into());
    older.usage = usage(Some(1_000));
    assert_eq!(
        f.handle.runtime().apply_session_observation(&older).await?,
        ObservationApplyOutcome::Applied
    );
    assert_eq!(
        session_facts(f.handle.pool(), f.session_db).await?,
        facts(Some("1"), "actual-model", Some(200_000))
    );
    f.cleanup().await
}

#[tokio::test]
async fn budget_refused_observation_leaves_session_row_unchanged() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let pool = f.handle.pool();
    let before = session_facts(pool, f.session_db).await?;
    let mut o = managed(f.session, 200_000)?;
    o.lifecycle = Some(SessionLifecycle::Ended);
    let limits = ObservationLimits {
        max_session_rows: 0,
        ..Default::default()
    };
    assert_eq!(
        f.handle
            .runtime()
            .apply_session_observation_with_limits(&o, &limits)
            .await?,
        ObservationApplyOutcome::BudgetRefused
    );
    assert_eq!(session_facts(pool, f.session_db).await?, before);
    assert_ne!(before.kind.as_deref(), Some("codex"));
    assert_eq!(before.model, None);
    assert_ne!(lifecycle(pool, f.session_db).await?.0, "ended");
    f.cleanup().await
}

#[tokio::test]
async fn terminal_runtime_lifecycle_ends_session() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let pool = f.handle.pool();
    let o = managed(f.session, 200_000)?;
    f.handle.runtime().apply_session_observation(&o).await?;
    assert_eq!(lifecycle(pool, f.session_db).await?.0, "active");
    let mut failed = later(&o, 1);
    failed.lifecycle = Some(SessionLifecycle::Failed);
    f.handle
        .runtime()
        .apply_session_observation(&failed)
        .await?;
    assert_eq!(
        lifecycle(pool, f.session_db).await?,
        ("ended".to_owned(), Some("runtime_ended".to_owned()))
    );
    f.cleanup().await
}

#[tokio::test]
async fn backfill_copies_pre_deploy_ledger_row() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let pool = f.handle.pool();
    let mut o = managed(f.session, 200_000)?;
    o.lifecycle = Some(SessionLifecycle::Ended);
    f.handle.runtime().apply_session_observation(&o).await?;
    sqlx::query(
        "UPDATE sessions.sessions
            SET client = NULL, client_version = NULL, model = NULL, context_window = NULL,
                kind = NULL, kind_rule = NULL, ended_at = NULL, ended_reason = NULL
          WHERE id = $1",
    )
    .bind(f.session_db)
    .execute(pool)
    .await?;
    let mut tx = pool.begin().await?;
    sqlx::raw_sql(BACKFILL).execute(&mut *tx).await?;
    tx.commit().await?;
    assert_eq!(
        session_facts(pool, f.session_db).await?,
        SessionFacts {
            kind: Some("codex".into()),
            kind_rule: Some("codex".into()),
            ..facts(Some("1"), "actual-model", Some(200_000))
        }
    );
    assert_eq!(
        lifecycle(pool, f.session_db).await?,
        ("ended".to_owned(), Some("runtime_ended".to_owned()))
    );
    f.cleanup().await
}

#[tokio::test]
async fn session_observation_v_unchanged() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let pool = f.handle.pool();
    sqlx::query("UPDATE sessions.sessions SET client_version = '0.9.0' WHERE id = $1")
        .bind(f.session_db)
        .execute(pool)
        .await?;
    let mut o = managed(f.session, 200_000)?;
    o.source.version = None;
    f.handle.runtime().apply_session_observation(&o).await?;
    let (runtime, version, model, window): (String, Option<String>, Option<String>, Option<i64>) =
        sqlx::query_as(
            "SELECT runtime, source_version, model, context_window
               FROM runtime.session_observation_v WHERE session_id = $1",
        )
        .bind(f.session_db)
        .fetch_one(pool)
        .await?;
    assert_eq!(runtime, "third-fixture");
    assert_eq!(version, None);
    assert_eq!(model.as_deref(), Some("actual-model"));
    assert_eq!(window, Some(200_000));
    f.cleanup().await
}
