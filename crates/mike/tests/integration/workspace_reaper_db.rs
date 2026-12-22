use crate::db_helpers;
use crate::test_db::TestDb;
use mike::store::persistence::proxy_repo::ProxyPersist as _;

use mike::mailbox_reaper::close_gone_launches;
use mike::store::persistence::PersistHandle;
use mike::store::persistence::launch::NewLaunch;
use mike::store::persistence::launch_repo::LaunchPersist as _;
use mike::store::persistence::workspace::RegisterWorkspaceSession;
use mike::workspace::Liveness;
use mike::workspace::boot_id::CURRENT_BOOT_ID;
use mike::workspace_reaper::sweep_once;

struct ReaperScenario {
    live_session: uuid::Uuid,
    dead_session: uuid::Uuid,
    null_pid_session: uuid::Uuid,
    stale_boot_session: uuid::Uuid,
}

async fn register_workspace_pid(
    handle: &PersistHandle,
    session_uuid: uuid::Uuid,
    project_path: &str,
    pid: Option<i32>,
) -> anyhow::Result<()> {
    handle
        .register_workspace_session(RegisterWorkspaceSession {
            session_uuid,
            project_path: Some(project_path),
            cwd: project_path,
            worktree: None,
            registered_via: "passive",
            intent: None,
            role: None,
            name: None,
            instructions: None,
            pid,
        })
        .await?;
    Ok(())
}

async fn seed_reaper_scenario(
    handle: &PersistHandle,
    project_path: &str,
) -> anyhow::Result<ReaperScenario> {
    let live_session = uuid::Uuid::new_v4();
    let dead_session = uuid::Uuid::new_v4();
    let null_pid_session = uuid::Uuid::new_v4();
    let stale_boot_session = uuid::Uuid::new_v4();

    register_workspace_pid(
        handle,
        live_session,
        project_path,
        Some(std::process::id() as i32),
    )
    .await?;
    register_workspace_pid(handle, dead_session, project_path, Some(i32::MAX - 1)).await?;
    register_workspace_pid(handle, null_pid_session, project_path, None).await?;
    register_workspace_pid(handle, stale_boot_session, project_path, Some(i32::MAX - 2)).await?;

    #[rustfmt::skip]
    sqlx::query(
        "UPDATE workspace.session_registrations
            SET boot_id = 'a-previous-boot'
          WHERE session_id = (SELECT id FROM sessions.sessions WHERE session_uuid = $1)",
    )
    .bind(stale_boot_session)
    .execute(handle.pool())
    .await?;

    Ok(ReaperScenario {
        live_session,
        dead_session,
        null_pid_session,
        stale_boot_session,
    })
}

async fn assert_sweep_outcomes(
    handle: &PersistHandle,
    scenario: &ReaperScenario,
) -> anyhow::Result<()> {
    assert_eq!(
        handle
            .proxy()
            .fetch_session_liveness(scenario.live_session)
            .await?,
        Some(Liveness::Live),
        "A1: a live pid must survive the sweep"
    );
    assert_eq!(
        handle
            .proxy()
            .fetch_session_liveness(scenario.dead_session)
            .await?,
        Some(Liveness::Ended),
        "A2: a dead pid must be reaped"
    );
    assert_eq!(
        handle
            .proxy()
            .fetch_session_liveness(scenario.null_pid_session)
            .await?,
        Some(Liveness::Live),
        "A3: a null pid must never be a reap candidate"
    );
    assert_eq!(
        handle
            .proxy()
            .fetch_session_liveness(scenario.stale_boot_session)
            .await?,
        Some(Liveness::Live),
        "A4: a stale-boot pid must never be reaped even if it looks dead"
    );
    Ok(())
}

async fn assert_reap_provenance(
    handle: &PersistHandle,
    dead_session: uuid::Uuid,
    live_session: uuid::Uuid,
) -> anyhow::Result<()> {
    let (reaped_at, released_at): (
        Option<chrono::DateTime<chrono::Utc>>,
        Option<chrono::DateTime<chrono::Utc>>,
    ) = sqlx::query_as(
        "SELECT reaped_at, released_at
               FROM workspace.session_registrations
              WHERE session_id = (SELECT id FROM sessions.sessions WHERE session_uuid = $1)",
    )
    .bind(dead_session)
    .fetch_one(handle.pool())
    .await?;
    assert!(
        reaped_at.is_some() && released_at.is_some(),
        "A2: a reaped row stamps reaped_at alongside released_at"
    );

    let live_reaped_at: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
        "SELECT reaped_at
           FROM workspace.session_registrations
          WHERE session_id = (SELECT id FROM sessions.sessions WHERE session_uuid = $1)",
    )
    .bind(live_session)
    .fetch_one(handle.pool())
    .await?;
    assert!(
        live_reaped_at.is_none(),
        "a clean-live row must never carry reap provenance"
    );
    Ok(())
}

async fn set_lease_expiry(
    handle: &PersistHandle,
    session_uuid: uuid::Uuid,
    hours_from_now: i32,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE workspace.session_registrations
            SET lease_expires_at = now() + make_interval(hours => $2)
          WHERE session_id = (SELECT id FROM sessions.sessions WHERE session_uuid = $1)",
    )
    .bind(session_uuid)
    .bind(hours_from_now)
    .execute(handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn sweep_lapsed_lease_reaped_on_any_boot_and_recent_lapse_kept() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = db.persist().await?;
    let project_path = format!("/tmp/reaper-lapse-test-{}", uuid::Uuid::new_v4());

    let long_lapsed = uuid::Uuid::new_v4();
    let recently_lapsed = uuid::Uuid::new_v4();
    register_workspace_pid(&handle, long_lapsed, &project_path, None).await?;
    register_workspace_pid(&handle, recently_lapsed, &project_path, None).await?;
    set_lease_expiry(&handle, long_lapsed, -48).await?;
    set_lease_expiry(&handle, recently_lapsed, -1).await?;

    sweep_once(&handle, "a-boot-that-matches-nothing").await;

    assert_eq!(
        handle.proxy().fetch_session_liveness(long_lapsed).await?,
        Some(Liveness::Ended),
        "a lease lapsed for more than a day is reaped whatever its boot"
    );
    assert_ne!(
        handle
            .proxy()
            .fetch_session_liveness(recently_lapsed)
            .await?,
        Some(Liveness::Ended),
        "a lease lapsed within the grace stays unreleased"
    );

    register_workspace_pid(&handle, long_lapsed, &project_path, None).await?;
    assert_eq!(
        handle.proxy().fetch_session_liveness(long_lapsed).await?,
        Some(Liveness::Live),
        "a reaped lapsed row returns to live on re-register"
    );

    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn sweep_reaps_only_dead_current_boot_pids() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let Some(boot_id) = CURRENT_BOOT_ID.clone() else {
        db.cleanup().await?;
        return Ok(());
    };
    let handle = db.persist().await?;

    let project_path = format!("/tmp/reaper-test-{}", uuid::Uuid::new_v4());
    let scenario = seed_reaper_scenario(&handle, &project_path).await?;

    sweep_once(&handle, &boot_id).await;

    assert_sweep_outcomes(&handle, &scenario).await?;
    assert_reap_provenance(&handle, scenario.dead_session, scenario.live_session).await?;

    register_workspace_pid(
        &handle,
        scenario.dead_session,
        &project_path,
        Some(std::process::id() as i32),
    )
    .await?;
    assert_eq!(
        handle
            .proxy()
            .fetch_session_liveness(scenario.dead_session)
            .await?,
        Some(Liveness::Live),
        "A5: a reaped row returns to live on re-register"
    );

    db.cleanup().await?;
    Ok(())
}

async fn release_state(
    pool: &sqlx::PgPool,
    session: uuid::Uuid,
) -> anyhow::Result<(bool, Option<String>)> {
    Ok(sqlx::query_as(
        "SELECT r.released_at IS NOT NULL, s.ended_reason
           FROM workspace.session_registrations r
           JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn reap_route_releases_a_gone_pid_at_once_and_keeps_a_live_one() -> anyhow::Result<()> {
    let Some(proxy) = db_helpers::start_proxy_with_db("http://127.0.0.1:1").await? else {
        return Ok(());
    };
    let handle = proxy.test_db.persist().await?;
    let project_path = format!("/tmp/reap-route-test-{}", uuid::Uuid::new_v4());
    let gone = uuid::Uuid::new_v4();
    let live = uuid::Uuid::new_v4();
    let own_pid = i32::try_from(std::process::id())?;
    register_workspace_pid(&handle, gone, &project_path, Some(i32::MAX - 1)).await?;
    register_workspace_pid(&handle, live, &project_path, Some(own_pid)).await?;

    let response = reqwest::Client::new()
        .post(format!("{}/api/workspace/reap", proxy.inspect_url))
        .send()
        .await?;

    assert_eq!(response.status(), reqwest::StatusCode::NO_CONTENT);
    assert_eq!(
        release_state(&proxy.pool, gone).await?,
        (true, Some("reaped_dead_pid".to_owned())),
        "a registration whose process is gone is released by the call"
    );
    assert_eq!(
        release_state(&proxy.pool, live).await?,
        (false, None),
        "a registration whose process is alive is kept"
    );

    proxy.shutdown.cancel();
    proxy.test_db.cleanup().await?;
    Ok(())
}

async fn open_launch(handle: &PersistHandle, session: uuid::Uuid) -> anyhow::Result<i64> {
    let mut new = NewLaunch::new("herdr", "/tmp/reaper-launch-test");
    new.session_uuid = Some(session);
    Ok(handle.launch().insert_launch(&new).await?)
}

async fn launch_close(
    handle: &PersistHandle,
    launch_id: i64,
) -> anyhow::Result<(Option<String>, Option<bool>)> {
    Ok(sqlx::query_as(
        "SELECT close_reason, close_process_exited FROM launch.launches WHERE id = $1",
    )
    .bind(launch_id)
    .fetch_one(handle.pool())
    .await?)
}

#[tokio::test]
async fn reaped_session_launch_is_closed_and_live_session_launch_stays_open() -> anyhow::Result<()>
{
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let Some(boot_id) = CURRENT_BOOT_ID.clone() else {
        db.cleanup().await?;
        return Ok(());
    };
    let handle = db.persist().await?;
    let project_path = format!("/tmp/reaper-launch-test-{}", uuid::Uuid::new_v4());
    let scenario = seed_reaper_scenario(&handle, &project_path).await?;
    let dead_launch = open_launch(&handle, scenario.dead_session).await?;
    let live_launch = open_launch(&handle, scenario.live_session).await?;

    sweep_once(&handle, &boot_id).await;
    close_gone_launches(&handle).await;

    assert_eq!(
        launch_close(&handle, dead_launch).await?,
        (Some("process reaped".to_owned()), Some(true)),
        "a reaped session's open launch is closed as process reaped"
    );
    assert_eq!(
        launch_close(&handle, live_launch).await?,
        (None, None),
        "a live session's launch stays open"
    );

    db.cleanup().await?;
    Ok(())
}
