use sqlx::PgPool;
use uuid::Uuid;

use crate::store::persistence::project_state::fixture::Fixture;

struct Ages {
    last_seen_min: i32,
    ended_min: Option<i32>,
}

async fn seed_session(pool: &PgPool, project_id: i64, ages: &Ages) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, ended_at, ended_reason)
         VALUES ($1, $2, now() - interval '3 hours',
                 now() - make_interval(mins => $3),
                 now() - make_interval(mins => $4),
                 CASE WHEN $4::int IS NULL THEN NULL ELSE 'killed' END)
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(project_id)
    .bind(ages.last_seen_min)
    .bind(ages.ended_min)
    .fetch_one(pool)
    .await?)
}

async fn seed_registration(
    pool: &PgPool,
    session_id: i64,
    project_id: i64,
    registered_min: i32,
    released_min: Option<i32>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO workspace.session_registrations
             (session_id, project_id, cwd, registered_at, lease_expires_at, released_at)
         VALUES ($1, $2, '/srv/session-state-test',
                 now() - make_interval(mins => $3),
                 now() - make_interval(mins => $3) + interval '15 minutes',
                 now() - make_interval(mins => $4))",
    )
    .bind(session_id)
    .bind(project_id)
    .bind(registered_min)
    .bind(released_min)
    .execute(pool)
    .await?;
    Ok(())
}

async fn lifecycle_of(
    pool: &PgPool,
    session_id: i64,
) -> anyhow::Result<(String, Option<String>, bool)> {
    Ok(sqlx::query_as(
        "SELECT lifecycle, ended_reason, ended_at IS NOT NULL
           FROM sessions.session_lifecycle WHERE session_id = $1",
    )
    .bind(session_id)
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn session_class_of_every_kind_and_null_maps_to_old_class() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let cases: [(Option<&str>, Option<&str>); 13] = [
        (Some("interactive"), Some("operator")),
        (Some("stage"), Some("operator")),
        (Some("unknown"), Some("operator")),
        (Some("print"), Some("synthetic")),
        (Some("ask_kit"), Some("synthetic")),
        (Some("wright_engineer"), Some("synthetic")),
        (Some("codex"), Some("synthetic")),
        (Some("agy"), Some("synthetic")),
        (Some("fleet_seat"), Some("fleet_seat")),
        (Some("template"), Some("template")),
        (Some("workflow"), Some("workflow")),
        (Some("subagent"), Some("subagent")),
        (None, None),
    ];
    for (kind, class) in cases {
        let got: Option<String> = sqlx::query_scalar("SELECT sessions.session_class_of($1)")
            .bind(kind)
            .fetch_one(fx.handle.pool())
            .await?;
        assert_eq!(got.as_deref(), class, "{kind:?}");
    }
    Ok(())
}

#[tokio::test]
async fn kind_rule_supersedes_rule_pairs_follow_rank_and_probe_rejection() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let cases = [
        ("probe", "probe_rejected", true),
        ("jev_probe", "probe_rejected", true),
        ("probe_rejected", "jev_probe", false),
        ("probe_rejected", "probe", false),
        ("lane", "path", true),
        ("none", "legacy_class", true),
        ("legacy_class", "none", false),
    ];
    for (old, new, expected) in cases {
        let got: bool = sqlx::query_scalar("SELECT sessions.kind_rule_supersedes($1, $2)")
            .bind(new)
            .bind(old)
            .fetch_one(fx.handle.pool())
            .await?;
        assert_eq!(got, expected, "{old} -> {new}");
    }
    let over_null: bool = sqlx::query_scalar("SELECT sessions.kind_rule_supersedes('none', NULL)")
        .fetch_one(fx.handle.pool())
        .await?;
    assert!(over_null);
    Ok(())
}

#[tokio::test]
async fn session_lifecycle_end_then_pre_a_reregistration_reads_open() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let ages = Ages {
        last_seen_min: 60,
        ended_min: Some(30),
    };
    let session = seed_session(pool, fx.sentinel, &ages).await?;
    seed_registration(pool, session, fx.sentinel, 5, None).await?;
    let (lifecycle, reason, ended) = lifecycle_of(pool, session).await?;
    assert_eq!(lifecycle, "open");
    assert_eq!(reason, None);
    assert!(!ended);
    Ok(())
}

#[tokio::test]
async fn session_lifecycle_recent_request_after_end_reads_active() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let ages = Ages {
        last_seen_min: 1,
        ended_min: Some(10),
    };
    let session = seed_session(pool, fx.sentinel, &ages).await?;
    let (lifecycle, reason, ended) = lifecycle_of(pool, session).await?;
    assert_eq!(lifecycle, "active");
    assert_eq!(reason, None);
    assert!(!ended);
    Ok(())
}

#[tokio::test]
async fn session_lifecycle_release_after_recent_request_reads_ended_released() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let ages = Ages {
        last_seen_min: 2,
        ended_min: None,
    };
    let session = seed_session(pool, fx.sentinel, &ages).await?;
    seed_registration(pool, session, fx.sentinel, 30, Some(1)).await?;
    let (lifecycle, reason, ended) = lifecycle_of(pool, session).await?;
    assert_eq!(lifecycle, "ended");
    assert_eq!(reason.as_deref(), Some("released"));
    assert!(ended);
    Ok(())
}
