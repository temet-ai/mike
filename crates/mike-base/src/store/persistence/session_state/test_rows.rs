use sqlx::PgPool;
use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::workspace::RegisterWorkspaceSession;

pub(super) const HOUR: i64 = 3600;

pub(super) async fn session(
    pool: &PgPool,
    project: i64,
    seen_secs_ago: i64,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now() - make_interval(secs => $3 + 60), now() - make_interval(secs => $3))
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(project)
    .bind(seen_secs_ago as f64)
    .fetch_one(pool)
    .await?)
}

pub(super) async fn uuid_of(pool: &PgPool, session_id: i64) -> anyhow::Result<Uuid> {
    Ok(
        sqlx::query_scalar("SELECT session_uuid FROM sessions.sessions WHERE id = $1")
            .bind(session_id)
            .fetch_one(pool)
            .await?,
    )
}

pub(super) async fn lease(
    pool: &PgPool,
    session_id: i64,
    project: i64,
    renewed_secs_ago: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO workspace.session_registrations
             (session_id, project_id, cwd, registered_at, lease_expires_at)
         VALUES ($1, $2, '/srv/session-state-sweep',
                 now() - make_interval(secs => $3),
                 now() - make_interval(secs => $3) + interval '15 minutes')",
    )
    .bind(session_id)
    .bind(project)
    .bind(renewed_secs_ago as f64)
    .execute(pool)
    .await?;
    Ok(())
}

pub(super) async fn pre_a_reregistration(pool: &PgPool, session_id: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE workspace.session_registrations
            SET registered_at = now(), released_at = NULL,
                lease_expires_at = now() + interval '15 minutes', reaped_at = NULL
          WHERE session_id = $1",
    )
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub(super) async fn shift_back(pool: &PgPool, session_id: i64, secs: i64) -> anyhow::Result<()> {
    let back = secs as f64;
    sqlx::query(
        "UPDATE sessions.sessions
            SET first_seen = first_seen - make_interval(secs => $2),
                last_seen = last_seen - make_interval(secs => $2),
                last_heartbeat_at = last_heartbeat_at - make_interval(secs => $2),
                ended_at = ended_at - make_interval(secs => $2)
          WHERE id = $1",
    )
    .bind(session_id)
    .bind(back)
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE workspace.session_registrations
            SET registered_at = registered_at - make_interval(secs => $2),
                lease_expires_at = lease_expires_at - make_interval(secs => $2),
                released_at = released_at - make_interval(secs => $2)
          WHERE session_id = $1",
    )
    .bind(session_id)
    .bind(back)
    .execute(pool)
    .await?;
    Ok(())
}

pub(super) async fn lifecycle(
    pool: &PgPool,
    session_id: i64,
) -> anyhow::Result<(String, Option<String>)> {
    Ok(sqlx::query_as(
        "SELECT lifecycle, ended_reason FROM sessions.session_lifecycle WHERE session_id = $1",
    )
    .bind(session_id)
    .fetch_one(pool)
    .await?)
}

pub(super) async fn register(handle: &PersistHandle, session: Uuid) -> anyhow::Result<i64> {
    handle
        .register_workspace_session(RegisterWorkspaceSession {
            session_uuid: session,
            project_path: Some("/srv/session-state-register"),
            cwd: "/srv/session-state-register",
            worktree: None,
            registered_via: "launcher",
            intent: None,
            role: None,
            name: None,
            instructions: None,
            pid: None,
        })
        .await?;
    Ok(
        sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(handle.pool())
            .await?,
    )
}
