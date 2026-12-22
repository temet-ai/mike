use uuid::Uuid;

use crate::store::models::RequestId;
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::session_tree::admit::{SightedVia, Sighting, admit};
use crate::store::persistence::session_tree::place::place_admitted;
use crate::store::persistence::workspace::RegisterWorkspaceSession;
use crate::workspace::{RegisteredVia, RosterScope};

use crate::store::persistence::session_tree::tree_fixture::{Repo, locations_at, row};

fn registration<'a>(
    session_uuid: Uuid,
    cwd: &'a str,
    worktree: Option<&'a str>,
) -> RegisterWorkspaceSession<'a> {
    RegisterWorkspaceSession {
        session_uuid,
        project_path: None,
        cwd,
        worktree,
        registered_via: "hook",
        intent: None,
        role: None,
        name: None,
        instructions: None,
        pid: None,
    }
}

async fn registered_project(fx: &Fixture, session: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT project_id FROM workspace.session_registrations WHERE session_id = $1",
    )
    .bind(session)
    .fetch_one(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn registration_in_new_repo_places_after_commit() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let repo = Repo::new()?;
    let session = Uuid::new_v4();
    assert_eq!(locations_at(&fx, &repo.root()).await?, 0);
    let registered = fx
        .handle
        .register_workspace_session(registration(session, &repo.cwd(), None))
        .await?;
    let location = registered
        .location_uuid
        .ok_or_else(|| anyhow::anyhow!("the registration did not place the session"))?;
    assert_eq!(registered.root_path.as_deref(), Some(repo.root().as_str()));
    assert_eq!(registered.machine_uuid, fx.machine);
    assert_ne!(registered.project_id, fx.sentinel);
    assert_eq!(locations_at(&fx, &repo.root()).await?, 1);
    let found = row(&fx, session).await?;
    assert_eq!(found.as_ref().and_then(|r| r.location_uuid), Some(location));
    assert_eq!(found.map(|r| r.project_id), Some(registered.project_id));
    Ok(())
}

#[tokio::test]
async fn registration_rolled_back_adds_no_location() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let repo = Repo::new()?;
    let session = Uuid::new_v4();
    let refused = fx
        .handle
        .register_workspace_session(registration(session, &repo.cwd(), Some("bad\0worktree")))
        .await;
    assert!(refused.is_err(), "a worktree with a NUL byte was stored");
    assert_eq!(row(&fx, session).await?, None);
    assert_eq!(locations_at(&fx, &repo.root()).await?, 0);
    Ok(())
}

#[tokio::test]
async fn placement_failure_keeps_committed_registration() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let repo = Repo::new()?;
    let session = Uuid::new_v4();
    let cwd = repo.cwd();
    let sighting = Sighting {
        session_uuid: session,
        machine_uuid: fx.machine,
        project_id: None,
        cwd: None,
        via: SightedVia::Registration(RegisteredVia::Hook),
        admits: false,
        first: crate::session_state::FirstSight::default(),
    }
    .with_cwd(Some(&cwd));
    let mut tx = fx.handle.pool().begin().await?;
    let admitted = admit(&mut tx, &sighting).await?;
    tx.commit().await?;
    let broken = fx.second_handle(fx.machine).await?;
    let map = broken.session_place_map();
    map.set(session.to_string(), fx.project("prior").await?);
    broken.pool().close().await;
    let kept = place_admitted(&broken, admitted.clone(), &sighting).await;
    assert_eq!(kept, admitted);
    assert_eq!(map.get(&session.to_string()), None);
    let found = row(&fx, session).await?;
    assert_eq!(found.as_ref().map(|r| r.id), Some(admitted.session_id));
    assert_eq!(found.and_then(|r| r.location_uuid), None);
    let retried = fx
        .handle
        .register_workspace_session(registration(session, &cwd, None))
        .await?;
    assert!(retried.location_uuid.is_some());
    Ok(())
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
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    assert_eq!(fx.request_projects(session).await?, vec![fx.sentinel]);
    let registered = fx
        .handle
        .register_workspace_session(registration(session, &repo.cwd(), None))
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
