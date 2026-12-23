use std::path::Path;

use sqlx::{Postgres, Transaction};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::fixture::{Fixture, Placed};
use super::missed::MissedSession;
use super::refresh::{self, Checkpoint, PROJECT_LOCATIONS};
use crate::change_feed::ChangeFeed;
use crate::store::persistence::session_tree::tree_fixture::{Repo, registration};
use crate::workspace::git_repo_test_support::write_repository;

fn at(project_id: i64, location: Uuid) -> Placed {
    Placed {
        project_id,
        location: Some(location),
        resolution: "location".to_string(),
    }
}

fn nowhere(fx: &Fixture) -> Placed {
    Placed {
        project_id: fx.sentinel,
        location: None,
        resolution: "unresolved".to_string(),
    }
}

async fn record_registration(fx: &Fixture, session: Uuid, project: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO workspace.session_registrations
             (session_id, project_id, cwd, registered_via, registered_at, lease_expires_at)
         SELECT id, $2, cwd, 'hook', now(), now() + interval '5 minutes'
           FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(session)
    .bind(project)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn an_hour_ago(fx: &Fixture, session: Uuid) -> anyhow::Result<()> {
    sqlx::query(
        "WITH old AS (
             UPDATE sessions.sessions SET first_seen = now() - interval '1 hour'
              WHERE session_uuid = $1 RETURNING id
         )
         UPDATE workspace.session_registrations r SET registered_at = now() - interval '1 hour'
           FROM old WHERE r.session_id = old.id",
    )
    .bind(session)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

async fn old_session(fx: &Fixture, cwd: &str) -> anyhow::Result<Uuid> {
    let session = fx.unresolved(cwd).await?;
    an_hour_ago(fx, session).await?;
    Ok(session)
}

async fn candidate(fx: &Fixture, session: Uuid) -> anyhow::Result<MissedSession> {
    fx.handle
        .missed_sessions(None)
        .await?
        .into_iter()
        .find(|missed| missed.session_uuid == session)
        .ok_or_else(|| anyhow::anyhow!("the session is not a candidate"))
}

async fn hold_requests(
    fx: &Fixture,
    session: Uuid,
) -> anyhow::Result<Transaction<'static, Postgres>> {
    let mut held = fx.handle.pool().begin().await?;
    sqlx::query(
        "SELECT r.id FROM requests.requests r JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1 FOR UPDATE OF r",
    )
    .bind(session)
    .fetch_one(&mut *held)
    .await?;
    Ok(held)
}

async fn wait_until_a_placement_waits(fx: &Fixture) -> anyhow::Result<()> {
    for _ in 0..500 {
        let waiting: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                             WHERE datname = current_database() AND wait_event_type = 'Lock'
                               AND query LIKE 'UPDATE requests.requests%')",
        )
        .fetch_one(fx.handle.pool())
        .await?;
        if waiting {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    anyhow::bail!("the registration's placement never waited on the request row")
}

#[tokio::test]
async fn sessions_left_unplaced_are_placed_at_start() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("missed-repo").await?;
    let location = fx.location(project, &fx.root("missed/repo")).await?;
    let session = fx
        .unresolved(&fx.root("missed/repo/.claude/worktrees/issue-1"))
        .await?;
    fx.requests(session, 2).await?;
    record_registration(&fx, session, project).await?;
    an_hour_ago(&fx, session).await?;

    let feed = ChangeFeed::new();
    let dirty = refresh::generation_subscription(&feed);
    let shutdown = CancellationToken::new();
    refresh::spawn_location_refresher(
        fx.handle.clone(),
        feed,
        dirty,
        shutdown.clone(),
        Checkpoint::pending(PROJECT_LOCATIONS),
    );

    let expected = at(project, location);
    for _ in 0..500 {
        if fx.placed(session).await? == expected {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    shutdown.cancel();
    assert_eq!(fx.placed(session).await?, expected);
    assert_eq!(fx.request_projects(session).await?, vec![project]);
    fx.db.cleanup().await
}

async fn stored_in_repository(
    fx: &Fixture,
    root: &Path,
    remote: Option<&str>,
) -> anyhow::Result<Uuid> {
    write_repository(root, remote)?;
    let cwd = root.join("src");
    std::fs::create_dir_all(&cwd)?;
    let session = old_session(fx, &cwd.to_string_lossy()).await?;
    fx.requests(session, 1).await?;
    Ok(session)
}

fn new_remote() -> String {
    format!("git@example.com:made-up/{}.git", Uuid::new_v4().simple())
}

#[tokio::test]
async fn stored_session_in_a_repository_no_location_covers_is_placed_from_its_remote()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let folder = tempfile::tempdir_in("/var/tmp")?;
    for name in ["api", "field notes of spring"] {
        let root = folder.path().join(name);
        let session = stored_in_repository(&fx, &root, Some(&new_remote())).await?;

        fx.handle.place_missed_sessions(None).await?;

        let placed = fx.placed(session).await?;
        let at_root = fx
            .handle
            .location_at(fx.machine, &root.to_string_lossy())
            .await?;
        assert_ne!(placed, nowhere(&fx), "{name}");
        assert_eq!(placed.location, at_root, "{name}");
        assert_eq!(
            fx.request_projects(session).await?,
            vec![placed.project_id],
            "{name}"
        );
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn stored_session_in_a_repository_without_a_remote_or_in_a_temporary_folder_is_left()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let kept = tempfile::tempdir_in("/var/tmp")?;
    let temporary = tempfile::tempdir_in("/tmp")?;
    let no_remote = stored_in_repository(&fx, &kept.path().join("drafts"), None).await?;
    let clone = temporary.path().join("api");
    let in_clone = stored_in_repository(&fx, &clone, Some(&new_remote())).await?;

    assert_eq!(fx.handle.missed_sessions(None).await?, vec![]);
    for session in [no_remote, in_clone] {
        assert_eq!(fx.placed(session).await?, nowhere(&fx));
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn stored_session_in_an_eval_worktree_is_placed_in_its_repositorys_project()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let repo = Repo::new()?;
    let project = fx.project("evaluated").await?;
    fx.location(project, &repo.root()).await?;
    let home = tempfile::tempdir_in("/var/tmp")?;
    let state = home.path().join(".local/state/temet-work-eval/state");
    let worktree = repo.add_worktree(&state.join("worktrees/atlas/1"))?;
    let clone = repo.clone_to(&state.join("readers/atlas"))?;
    let in_worktree = old_session(&fx, &worktree).await?;
    let in_clone = old_session(&fx, &clone).await?;

    fx.handle.place_missed_sessions(None).await?;

    let own = fx.handle.location_at(fx.machine, &worktree).await?;
    let own = own.ok_or_else(|| anyhow::anyhow!("the eval worktree has no location"))?;
    assert_eq!(fx.placed(in_worktree).await?, at(project, own));
    assert_eq!(fx.placed(in_clone).await?, nowhere(&fx));
    fx.db.cleanup().await
}

#[tokio::test]
async fn missed_session_pass_leaves_the_rest_alone() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("alone-repo").await?;
    let root = fx.root("alone/repo");
    let location = fx.location(project, &root).await?;
    fx.location_on(fx.other_machine, project, &root).await?;

    let operators = fx
        .session_on(
            Some(fx.machine),
            Some(&root),
            Some((fx.sentinel, None, "operator")),
        )
        .await?;
    an_hour_ago(&fx, operators).await?;
    let elsewhere = fx
        .session_on(Some(fx.other_machine), Some(&root), None)
        .await?;
    an_hour_ago(&fx, elsewhere).await?;
    let unknown = old_session(&fx, &fx.root("alone-unknown")).await?;
    let fresh = fx.unresolved(&root).await?;
    let registered_again = old_session(&fx, &root).await?;
    let taken = candidate(&fx, registered_again).await?;
    record_registration(&fx, registered_again, project).await?;
    assert!(!fx.handle.place_missed_session(&taken).await?);
    let marked = old_session(&fx, &root).await?;
    let placing = fx.handle.placing_session(marked);

    assert_eq!(fx.handle.place_missed_sessions(None).await?, 0);
    assert_eq!(fx.placed(marked).await?, nowhere(&fx));

    drop(placing);
    assert_eq!(fx.handle.place_missed_sessions(None).await?, 1);
    assert_eq!(fx.placed(marked).await?, at(project, location));

    assert_eq!(fx.handle.place_missed_sessions(None).await?, 0);
    for session in [elsewhere, unknown, fresh, registered_again] {
        assert_eq!(fx.placed(session).await?, nowhere(&fx));
    }
    assert_eq!(fx.placed(operators).await?.resolution, "operator");
    assert_eq!(fx.placed(operators).await?.location, None);
    fx.db.cleanup().await
}

#[tokio::test]
async fn missed_session_pass_yields_to_a_live_registration() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let first = fx.project("yield-a").await?;
    let second = fx.project("yield-b").await?;
    let (folder_a, folder_b) = (fx.root("yield/a"), fx.root("yield/b"));
    fx.location(first, &folder_a).await?;
    let location_b = fx.location(second, &folder_b).await?;

    let session = old_session(&fx, &folder_a).await?;
    fx.requests(session, 1).await?;
    let taken = candidate(&fx, session).await?;
    let held = hold_requests(&fx, session).await?;
    let (handle, cwd) = (fx.handle.clone(), folder_b.clone());
    let registering = tokio::spawn(async move {
        handle
            .register_workspace_session(registration(session, &cwd))
            .await
    });
    wait_until_a_placement_waits(&fx).await?;

    assert_eq!(fx.handle.place_missed_sessions(None).await?, 0);
    assert!(!fx.handle.place_missed_session(&taken).await?);
    assert_eq!(fx.placed(session).await?, nowhere(&fx));

    held.rollback().await?;
    registering.await??;
    an_hour_ago(&fx, session).await?;
    assert!(!fx.handle.place_missed_session(&taken).await?);
    assert_eq!(fx.placed(session).await?, at(second, location_b));
    assert_eq!(fx.request_projects(session).await?, vec![second]);

    let moved = old_session(&fx, &folder_a).await?;
    let taken = candidate(&fx, moved).await?;
    let unknown = fx.root("yield-unknown");
    fx.handle
        .register_workspace_session(registration(moved, &unknown))
        .await?;
    an_hour_ago(&fx, moved).await?;
    assert!(!fx.handle.place_missed_session(&taken).await?);
    assert_eq!(fx.placed(moved).await?, nowhere(&fx));
    fx.db.cleanup().await
}
