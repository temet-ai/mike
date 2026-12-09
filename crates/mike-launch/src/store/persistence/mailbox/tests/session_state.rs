use crate::store::persistence::launch_repo::LaunchPersist as _;
use uuid::Uuid;

use crate::session_state::EndReason;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch::NewLaunch;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};
use crate::store::persistence::workspace::RegisterWorkspaceSession;
use crate::workspace::Liveness;

const PROJECT: &str = "/tmp/mail-session-state";
const ROLE: &str = "reviewer";

struct Fx {
    db: TestDbHandle,
    handle: PersistHandle,
    sender: Uuid,
}

async fn fixture() -> anyhow::Result<Option<Fx>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let handle = db.persist().await?;
    Ok(Some(Fx {
        db,
        handle,
        sender: Uuid::new_v4(),
    }))
}

async fn register(handle: &PersistHandle, session: Uuid) -> anyhow::Result<i64> {
    let registered = handle
        .register_workspace_session(RegisterWorkspaceSession {
            session_uuid: session,
            project_path: Some(PROJECT),
            cwd: PROJECT,
            worktree: None,
            registered_via: "launcher",
            intent: None,
            role: Some(ROLE),
            name: None,
            instructions: None,
            pid: None,
        })
        .await?;
    Ok(registered.project_id)
}

async fn run(handle: &PersistHandle, sql: &'static str, session: Uuid) -> anyhow::Result<()> {
    sqlx::query(sql)
        .bind(session)
        .execute(handle.pool())
        .await?;
    Ok(())
}

async fn recipients(fx: &Fx, project: i64) -> anyhow::Result<Vec<Uuid>> {
    Ok(fx
        .handle
        .launch()
        .resolve_role_recipients(project, ROLE, fx.sender)
        .await?)
}

async fn lifecycle(
    handle: &PersistHandle,
    session: Uuid,
) -> anyhow::Result<(String, Option<String>)> {
    Ok(sqlx::query_as(
        "SELECT l.lifecycle, l.ended_reason
           FROM sessions.session_lifecycle l
           JOIN sessions.sessions s ON s.id = l.session_id
          WHERE s.session_uuid = $1",
    )
    .bind(session)
    .fetch_one(handle.pool())
    .await?)
}

const PRE_A_RELEASE: &str = "UPDATE workspace.session_registrations r SET released_at = now()
      FROM sessions.sessions s WHERE s.id = r.session_id AND s.session_uuid = $1";
const PRE_A_REREGISTRATION: &str = "UPDATE workspace.session_registrations r
       SET registered_at = now(), released_at = NULL,
           lease_expires_at = now() + interval '15 minutes'
      FROM sessions.sessions s WHERE s.id = r.session_id AND s.session_uuid = $1";

#[tokio::test]
async fn mail_skips_session_with_lapsed_lease_before_24h() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let (quiet, busy) = (Uuid::new_v4(), Uuid::new_v4());
    let project = register(&fx.handle, quiet).await?;
    register(&fx.handle, busy).await?;
    sqlx::query(
        "UPDATE sessions.sessions s
            SET last_seen = now() - u.seen::interval,
                last_heartbeat_at = now() - interval '20 minutes'
           FROM unnest($1::uuid[], $2::text[]) AS u(session_uuid, seen)
          WHERE s.session_uuid = u.session_uuid",
    )
    .bind(vec![quiet, busy])
    .bind(vec!["20 minutes", "5 minutes"])
    .execute(fx.handle.pool())
    .await?;
    sqlx::query(
        "UPDATE workspace.session_registrations r
            SET registered_at = now() - interval '40 minutes',
                lease_expires_at = now() - interval '5 minutes'
           FROM sessions.sessions s WHERE s.id = r.session_id AND s.session_uuid = ANY($1)",
    )
    .bind(vec![quiet, busy])
    .execute(fx.handle.pool())
    .await?;
    assert_eq!(recipients(&fx, project).await?, vec![busy]);
    assert_eq!(lifecycle(&fx.handle, quiet).await?.0, "idle");
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_and_mail_agree_on_pre_a_release() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let session = Uuid::new_v4();
    let project = register(&fx.handle, session).await?;
    run(&fx.handle, PRE_A_RELEASE, session).await?;
    assert_eq!(
        fx.handle.fetch_session_liveness(session).await?,
        Some(Liveness::Ended)
    );
    assert!(recipients(&fx, project).await?.is_empty());
    fx.db.cleanup().await
}

#[tokio::test]
async fn roster_and_mail_agree_on_pre_a_reregistration() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let session = Uuid::new_v4();
    let project = register(&fx.handle, session).await?;
    fx.handle.end_workspace_registration(session, None).await?;
    assert!(recipients(&fx, project).await?.is_empty());
    run(&fx.handle, PRE_A_REREGISTRATION, session).await?;
    assert_eq!(
        fx.handle.fetch_session_liveness(session).await?,
        Some(Liveness::Live)
    );
    assert_eq!(recipients(&fx, project).await?, vec![session]);
    fx.db.cleanup().await
}

#[tokio::test]
async fn kill_ends_with_killed() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let session = Uuid::new_v4();
    let project = register(&fx.handle, session).await?;
    fx.handle.end_workspace_registration(session, None).await?;
    run(&fx.handle, PRE_A_REREGISTRATION, session).await?;
    let mut new = NewLaunch::new("herdr", PROJECT);
    new.session_uuid = Some(session);
    let launch = fx.handle.launch().insert_launch(&new).await?;

    fx.handle
        .launch()
        .record_launch_closed_ending(launch, "kill --session", Some(true), EndReason::Killed)
        .await?;

    assert_eq!(
        lifecycle(&fx.handle, session).await?,
        ("ended".to_owned(), Some("killed".to_owned()))
    );
    assert!(recipients(&fx, project).await?.is_empty());
    assert_eq!(
        fx.handle.fetch_session_liveness(session).await?,
        Some(Liveness::Ended)
    );
    fx.db.cleanup().await
}
