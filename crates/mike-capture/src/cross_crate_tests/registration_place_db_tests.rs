use uuid::Uuid;

use crate::store::models::RequestId;
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::session_tree::tree_fixture::{Fixture, Repo, registration, row};
use crate::workspace::RosterScope;

async fn registered_project(fx: &Fixture, session: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT project_id FROM workspace.session_registrations WHERE session_id = $1",
    )
    .bind(session)
    .fetch_one(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn first_registration_in_new_repo_lists_session_in_project_roster() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let repo = Repo::new()?;
    let session = Uuid::new_v4();
    let req = crate::store::tests::make_test_request(
        Some(RequestId::from_raw(63_101)),
        &session.to_string(),
    );
    fx.handle
        .capture_rows()
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    assert_eq!(fx.request_projects(session).await?, vec![fx.sentinel]);
    let registered = fx
        .handle
        .register_workspace_session(registration(session, &repo.cwd()))
        .await?;
    let project = registered.project_id;
    assert_ne!(project, fx.sentinel);
    let id = row(&fx, session).await?.map(|r| r.id).unwrap_or_default();
    assert_eq!(registered_project(&fx, id).await?, project);
    assert_eq!(fx.request_projects(session).await?, vec![project]);
    let roster = fx
        .handle
        .fetch_workspace_roster(project, RosterScope::Live)
        .await?;
    assert!(roster.iter().any(|entry| entry.session_uuid == session));
    Ok(())
}
