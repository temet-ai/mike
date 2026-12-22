use crate::store::persistence::capture_repo::CapturePersist as _;
use std::time::Duration;

use uuid::Uuid;

use crate::store::models::{InterceptedRequest, RequestId};
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::workspace::RegisterWorkspaceSession;
use crate::store::persistence::{HeldPolicy, Recorded, RowState};
use crate::store::tests::make_test_request;

fn registration(session_uuid: Uuid, cwd: &str) -> RegisterWorkspaceSession<'_> {
    RegisterWorkspaceSession {
        session_uuid,
        project_path: None,
        cwd,
        worktree: None,
        registered_via: "hook",
        intent: None,
        role: None,
        name: None,
        instructions: None,
        pid: None,
    }
}

async fn holding_fixture() -> anyhow::Result<Fixture> {
    let fx = Fixture::new().await?;
    fx.handle.hold_unplaced_requests(Duration::from_secs(60));
    Ok(fx)
}

async fn opened(fx: &Fixture, session: Uuid) -> anyhow::Result<InterceptedRequest> {
    let id = RequestId::from_raw(fx.handle.reserve_request_id().await? as u64);
    fx.handle.hold_request_row(id);
    let mut req = make_test_request(Some(id), &session.to_string());
    req.completed_at = Some(chrono::Utc::now());
    req.request_headers.push((
        "user-agent".to_string(),
        "claude-cli/2.1.337 (external, cli)".to_string(),
    ));
    Ok(req)
}

#[tokio::test]
async fn record_request_other_client_writes_unplaced_session_now() -> anyhow::Result<()> {
    let fx = holding_fixture().await?;
    let mut req = opened(&fx, Uuid::new_v4()).await?;
    req.request_headers.clear();

    let recorded = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::Hold)
        .await?;

    assert!(matches!(recorded, Recorded::Written(_)), "{recorded:?}");
    assert_eq!(row_project(&fx, &req).await?, Some(fx.sentinel));
    Ok(())
}

async fn row_project(fx: &Fixture, req: &InterceptedRequest) -> anyhow::Result<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT project_id FROM requests.requests WHERE id = $1")
            .bind(req.id.as_u64() as i64)
            .fetch_optional(fx.handle.pool())
            .await?,
    )
}

async fn resolution(fx: &Fixture, session: Uuid) -> anyhow::Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT project_resolution FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(session)
    .fetch_one(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn record_request_unplaced_new_session_writes_placed_project() -> anyhow::Result<()> {
    let fx = holding_fixture().await?;
    let project = fx.project("hold/repo").await?;
    fx.location(project, &fx.root("hold/repo")).await?;
    let session = Uuid::new_v4();
    let req = opened(&fx, session).await?;

    let first = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::Hold)
        .await?;

    assert!(
        matches!(first, Recorded::HeldForPlacement(_)),
        "an unplaced new session's request was not held: {first:?}"
    );
    assert_eq!(
        fx.handle.request_row_state(req.id),
        RowState::HeldForPlacement
    );
    assert_eq!(row_project(&fx, &req).await?, None);

    fx.handle
        .register_workspace_session(registration(session, &fx.root("hold/repo/src")))
        .await?;
    let second = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::Hold)
        .await?;

    assert!(matches!(second, Recorded::Written(_)), "{second:?}");
    assert_eq!(row_project(&fx, &req).await?, Some(project));
    assert_eq!(resolution(&fx, session).await?, "location");
    Ok(())
}

#[tokio::test]
async fn record_request_unplaced_session_past_wait_writes_now() -> anyhow::Result<()> {
    let fx = holding_fixture().await?;
    let session = fx.session_on(Some(fx.machine), None, None).await?;
    sqlx::query(
        "UPDATE sessions.sessions SET first_seen = now() - interval '2 minutes'
          WHERE session_uuid = $1",
    )
    .bind(session)
    .execute(fx.handle.pool())
    .await?;
    let req = opened(&fx, session).await?;

    let recorded = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::Hold)
        .await?;

    assert!(matches!(recorded, Recorded::Written(_)), "{recorded:?}");
    assert_eq!(row_project(&fx, &req).await?, Some(fx.sentinel));
    Ok(())
}

#[tokio::test]
async fn record_request_registered_unplaced_session_writes_now() -> anyhow::Result<()> {
    let fx = holding_fixture().await?;
    let session = Uuid::new_v4();
    fx.handle
        .register_workspace_session(registration(session, &fx.root("nowhere/known")))
        .await?;
    assert_eq!(resolution(&fx, session).await?, "unresolved");
    let req = opened(&fx, session).await?;

    let recorded = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::Hold)
        .await?;

    assert!(matches!(recorded, Recorded::Written(_)), "{recorded:?}");
    assert!(row_project(&fx, &req).await?.is_some());
    Ok(())
}

#[tokio::test]
async fn record_request_session_being_placed_is_held() -> anyhow::Result<()> {
    let fx = holding_fixture().await?;
    let session = Uuid::new_v4();
    fx.handle
        .register_workspace_session(registration(session, &fx.root("nowhere/yet")))
        .await?;
    let req = opened(&fx, session).await?;
    let placing = fx.handle.placing_session(session);

    let held = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::Hold)
        .await?;
    drop(placing);
    let written = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::Hold)
        .await?;

    assert!(matches!(held, Recorded::HeldForPlacement(_)), "{held:?}");
    assert!(matches!(written, Recorded::Written(_)), "{written:?}");
    Ok(())
}

#[tokio::test]
async fn record_request_hold_off_writes_unplaced_session_now() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let req = opened(&fx, Uuid::new_v4()).await?;

    let recorded = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::Hold)
        .await?;

    assert!(matches!(recorded, Recorded::Written(_)), "{recorded:?}");
    assert_eq!(row_project(&fx, &req).await?, Some(fx.sentinel));
    Ok(())
}

#[tokio::test]
async fn record_request_dispatch_only_policy_skips_placement_hold() -> anyhow::Result<()> {
    let fx = holding_fixture().await?;
    let req = opened(&fx, Uuid::new_v4()).await?;

    let recorded = fx
        .handle
        .capture_rows()
        .record_request(&req, HeldPolicy::HoldForDispatch)
        .await?;

    assert!(matches!(recorded, Recorded::Written(_)), "{recorded:?}");
    Ok(())
}
