use uuid::Uuid;

use super::fixture::{Fixture, Placed};
use super::place::PlacementSource;
use crate::store::persistence::session_projects::AssignSessionProjectError;
use crate::store::persistence::session_tree::tree_fixture::Repo;
use crate::store::persistence::workspace::RegisterWorkspaceSession;

fn registration(session_uuid: Uuid, cwd: &str) -> RegisterWorkspaceSession<'_> {
    RegisterWorkspaceSession {
        session_uuid,
        project_path: Some(cwd),
        cwd,
        worktree: None,
        registered_via: "launcher",
        intent: None,
        role: None,
        name: None,
        instructions: None,
        pid: None,
    }
}

async fn project_count(fx: &Fixture) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM projects.projects")
        .fetch_one(fx.handle.pool())
        .await?)
}

async fn location_count(fx: &Fixture) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM projects.locations")
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn automatic_bind_records_location_resolution() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("place-repo").await?;
    let location = fx.location(project, &fx.root("pl/repo")).await?;
    let cwd = fx.root("pl/repo/src");
    let session = fx.unresolved(&cwd).await?;
    fx.requests(session, 3).await?;

    let placed = fx
        .handle
        .place_session(session, &cwd)
        .await?
        .ok_or_else(|| anyhow::anyhow!("not placed"))?;

    assert_eq!(placed.project_id, project);
    assert_eq!(placed.location_uuid, Some(location));
    assert_eq!(placed.source, PlacementSource::Location);
    assert_eq!(
        fx.placed(session).await?,
        Placed {
            project_id: project,
            location: Some(location),
            resolution: "location".to_string(),
        }
    );
    assert_eq!(fx.request_projects(session).await?, vec![project]);
    Ok(())
}

#[tokio::test]
async fn registration_places_after_commit() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("reg-repo").await?;
    let location = fx.location(project, &fx.root("reg/repo")).await?;
    let session = Uuid::new_v4();
    let cwd = fx.root("reg/repo/crates");

    let registered = fx
        .handle
        .register_workspace_session(registration(session, &cwd))
        .await?;

    assert_eq!(registered.project_id, project);
    assert_eq!(registered.project_resolution, "location");
    assert_eq!(registered.project_path, Some(fx.root("reg-repo")));
    let placed = fx.placed(session).await?;
    assert_eq!(placed.location, Some(location));
    assert_eq!(placed.resolution, "location");
    Ok(())
}

#[tokio::test]
async fn registration_with_unknown_path_creates_no_project() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let before = project_count(&fx).await?;
    let session = Uuid::new_v4();
    let cwd = fx.root("reg/unknown/x");

    let registered = fx
        .handle
        .register_workspace_session(registration(session, &cwd))
        .await?;

    assert_eq!(project_count(&fx).await?, before);
    assert_eq!(registered.project_id, fx.sentinel);
    assert_eq!(registered.project_path, None);
    assert_eq!(fx.placed(session).await?.resolution, "unresolved");
    Ok(())
}

#[tokio::test]
async fn backfill_places_git_session_without_location_under_known_root() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("bf-repo").await?;
    let stub = fx.project("bf-stub").await?;
    let location = fx.location(project, &fx.root("bf/repo")).await?;
    let session = fx
        .session_on(
            Some(fx.machine),
            Some(&fx.root("bf/repo/sub")),
            Some((stub, None, "git")),
        )
        .await?;

    let report = fx.handle.backfill_local_sessions(None, true, 5).await?;

    assert_eq!(report.placed, 1);
    assert_eq!(
        fx.placed(session).await?,
        Placed {
            project_id: project,
            location: Some(location),
            resolution: "location".to_string(),
        }
    );
    Ok(())
}

#[tokio::test]
async fn backfill_is_local_to_the_host_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("bf-both").await?;
    let remote = fx
        .location_on(fx.other_machine, project, &fx.root("bfo/repo"))
        .await?;
    let local = fx.location(project, &fx.root("bfh/repo")).await?;
    let remote_session = fx
        .session_on(Some(fx.other_machine), Some(&fx.root("bfo/repo/x")), None)
        .await?;
    let local_session = fx.unresolved(&fx.root("bfh/repo/x")).await?;

    let report = fx.handle.backfill_local_sessions(None, true, 5).await?;

    assert_eq!(report.candidates, 1);
    assert_eq!(fx.placed(local_session).await?.location, Some(local));
    assert_eq!(
        fx.placed(remote_session).await?,
        Placed {
            project_id: fx.sentinel,
            location: None,
            resolution: "unresolved".to_string(),
        }
    );
    let remote_done: bool = sqlx::query_scalar(
        "SELECT replacement_done_at IS NOT NULL FROM projects.locations WHERE location_uuid = $1",
    )
    .bind(remote)
    .fetch_one(fx.handle.pool())
    .await?;
    assert!(remote_done);
    Ok(())
}

#[tokio::test]
async fn assign_session_project_clears_location_and_unknown_is_refused() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("as-repo").await?;
    let target = fx.project("as-target").await?;
    sqlx::query("UPDATE projects.projects SET custom_name = 'assign-target' WHERE id = $1")
        .bind(target)
        .execute(fx.handle.pool())
        .await?;
    let location = fx.location(project, &fx.root("as/repo")).await?;
    let session = fx
        .located(&fx.root("as/repo/x"), project, location, "location")
        .await?;
    fx.requests(session, 2).await?;

    let assigned = fx
        .handle
        .assign_session_project(session, "assign-target")
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;

    assert_eq!(assigned.project_id, target);
    assert_eq!(
        fx.placed(session).await?,
        Placed {
            project_id: target,
            location: None,
            resolution: "operator".to_string(),
        }
    );
    assert_eq!(fx.request_projects(session).await?, vec![target]);

    let before = project_count(&fx).await?;
    let unknown = fx
        .handle
        .assign_session_project(session, "no-such-project-anywhere")
        .await;
    assert!(matches!(
        unknown,
        Err(AssignSessionProjectError::UnknownProject(_))
    ));
    assert_eq!(project_count(&fx).await?, before);
    assert_eq!(fx.placed(session).await?.project_id, target);
    Ok(())
}

#[tokio::test]
async fn place_session_clears_location_rule_no_longer_gives() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("leave-repo").await?;
    let location = fx.location(project, &fx.root("leave/repo")).await?;
    let first = fx.root("leave/repo/src");
    let session = fx.unresolved(&first).await?;
    fx.requests(session, 2).await?;
    fx.handle.place_session(session, &first).await?;
    assert_eq!(fx.placed(session).await?.location, Some(location));

    let elsewhere = fx.root("leave/scratch/warm/cwd");
    fx.handle
        .register_workspace_session(RegisterWorkspaceSession {
            registered_via: "hook",
            project_path: None,
            ..registration(session, &elsewhere)
        })
        .await?;

    let placed = fx.placed(session).await?;
    assert_eq!(
        placed.location, None,
        "the rule gives {elsewhere} no location"
    );
    assert_eq!(placed.resolution, "unresolved");
    assert_ne!(placed.project_id, project);
    assert!(
        !fx.request_projects(session).await?.contains(&project),
        "the session's requests leave the old project with it"
    );
    Ok(())
}

#[tokio::test]
async fn linked_worktree_in_a_temporary_folder_takes_its_repositorys_project() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let repo = Repo::new()?;
    let project = fx.project("temp-worktree-repo").await?;
    let location = fx.location(project, &repo.root()).await?;
    fx.handle
        .set_location_origin(location, &repo.origin())
        .await?;
    let scratch = tempfile::tempdir()?;
    let worktree = repo.add_worktree(&scratch.path().join("worktree"))?;
    let clone = repo.clone_to(&scratch.path().join("clone"))?;
    let locations = location_count(&fx).await?;

    let session = Uuid::new_v4();
    let registered = fx
        .handle
        .register_workspace_session(registration(session, &worktree))
        .await?;
    let in_clone = Uuid::new_v4();
    fx.handle
        .register_workspace_session(registration(in_clone, &clone))
        .await?;
    let missed = fx.unresolved(&worktree).await?;
    fx.requests(missed, 1).await?;
    sqlx::query(
        "UPDATE sessions.sessions SET first_seen = now() - interval '1 hour'
          WHERE session_uuid = $1",
    )
    .bind(missed)
    .execute(fx.handle.pool())
    .await?;
    assert_eq!(fx.handle.place_missed_sessions(None).await?, 1);

    let by_repository = Placed {
        project_id: project,
        location: None,
        resolution: "git".to_string(),
    };
    assert_eq!(registered.project_id, project);
    assert_eq!(fx.placed(session).await?, by_repository);
    assert_eq!(fx.placed(missed).await?, by_repository);
    assert_eq!(fx.request_projects(missed).await?, vec![project]);
    assert_eq!(fx.placed(in_clone).await?.resolution, "unresolved");
    assert_eq!(fx.placed(in_clone).await?.project_id, fx.sentinel);
    assert_eq!(location_count(&fx).await?, locations);
    fx.db.cleanup().await
}
