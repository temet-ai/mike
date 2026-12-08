use chrono::{DateTime, Utc};

use crate::session_state::lifecycle::tests::{cases, now};
use crate::session_state::{Lifecycle, LifecycleFacts};
use crate::store::persistence::project_state::fixture::Fixture;

fn ago(at: Option<DateTime<Utc>>) -> Option<f64> {
    at.map(|at| (now() - at).num_milliseconds() as f64 / 1000.0)
}

async fn sql_lifecycle(
    fx: &Fixture,
    facts: &LifecycleFacts,
) -> anyhow::Result<(String, bool)> {
    Ok(sqlx::query_as(
        "WITH f AS (
             SELECT now() - make_interval(secs => $1) AS last_seen,
                    now() - make_interval(secs => $2) AS last_heartbeat_at,
                    now() - make_interval(secs => $3) AS ended_at,
                    now() - make_interval(secs => $4) AS lease_renewed_at,
                    now() - make_interval(secs => $5) AS released_at)
         SELECT sessions.lifecycle(last_seen, last_heartbeat_at, ended_at,
                                   lease_renewed_at, released_at),
                sessions.effective_end(last_seen, last_heartbeat_at, ended_at,
                                       lease_renewed_at, released_at) IS NOT NULL
           FROM f",
    )
    .bind(ago(facts.last_seen))
    .bind(ago(facts.last_heartbeat_at))
    .bind(ago(facts.ended_at))
    .bind(ago(facts.lease_renewed_at))
    .bind(ago(facts.released_at))
    .fetch_one(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn lifecycle_sql_matches_rust() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    for (name, facts, expected) in cases() {
        let (sql, sql_ended) = sql_lifecycle(&fx, &facts).await?;
        assert_eq!(Lifecycle::parse(&sql), Some(expected), "{name}");
        assert_eq!(Lifecycle::of(&facts, now()), expected, "{name}");
        assert_eq!(sql_ended, facts.effective_end().is_some(), "{name}");
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn effective_end_null_after_resume() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let resumed: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT sessions.effective_end(now() - interval '1 minute', NULL,
                                       now() - interval '10 minutes', NULL, NULL)",
    )
    .fetch_one(fx.handle.pool())
    .await?;
    assert_eq!(resumed, None);
    let ended: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT sessions.effective_end(now() - interval '10 minutes', NULL,
                                       now() - interval '1 minute', NULL, NULL)",
    )
    .fetch_one(fx.handle.pool())
    .await?;
    assert!(ended.is_some());
    fx.db.cleanup().await
}
