use chrono::{Duration, Utc};
use uuid::Uuid;

use super::fixture::{Fixture, Placed};
use super::place::move_session;
use super::replace::BATCH_REQUEST_ROWS;
use super::write::AddedLocation;

fn at(project: i64, location: Uuid) -> Placed {
    Placed {
        project_id: project,
        location: Some(location),
        resolution: "location".to_string(),
    }
}

fn added(result: AddedLocation) -> anyhow::Result<Uuid> {
    match result {
        AddedLocation::Added(location) => Ok(location),
        other => anyhow::bail!("location not added: {other:?}"),
    }
}

async fn session_id(fx: &Fixture, session: Uuid) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

async fn request_versions(fx: &Fixture, session: Uuid) -> anyhow::Result<Vec<(i64, String)>> {
    Ok(sqlx::query_as(
        "SELECT r.project_id, r.xmin::text FROM requests.requests r
           JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1 ORDER BY r.id",
    )
    .bind(session)
    .fetch_all(fx.handle.pool())
    .await?)
}

async fn replacement_pending(fx: &Fixture, location: Uuid) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT replacement_done_at IS NULL FROM projects.locations WHERE location_uuid = $1",
    )
    .bind(location)
    .fetch_one(fx.handle.pool())
    .await?)
}

#[tokio::test]
async fn add_location_moves_sessions_out_of_container() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let outer = fx.project("rc-box").await?;
    let inner = fx.project("rc-inner").await?;
    let container = fx.location(outer, &fx.root("rc/box")).await?;
    let session = fx
        .located(&fx.root("rc/box/inner/x"), outer, container, "location")
        .await?;
    fx.requests(session, 2).await?;

    let location = added(
        fx.handle
            .add_location(inner, fx.machine, &fx.root("rc/box/inner"))
            .await?,
    )?;

    assert_eq!(fx.placed(session).await?, at(inner, location));
    assert_eq!(fx.request_projects(session).await?, vec![inner]);
    assert!(!replacement_pending(&fx, location).await?);
    Ok(())
}

#[tokio::test]
async fn add_location_moves_sessions_from_shallower_location() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("rs-repo").await?;
    let repo = fx.location(project, &fx.root("rs/repo")).await?;
    let session = fx
        .located(&fx.root("rs/repo/wt/src"), project, repo, "location")
        .await?;
    fx.requests(session, 3).await?;
    let before = request_versions(&fx, session).await?;

    let worktree = added(
        fx.handle
            .add_location(project, fx.machine, &fx.root("rs/repo/wt"))
            .await?,
    )?;

    assert_eq!(fx.placed(session).await?, at(project, worktree));
    assert_eq!(request_versions(&fx, session).await?, before);
    assert!(before.iter().all(|(id, _)| *id == project));
    Ok(())
}

#[tokio::test]
async fn add_location_cross_project_sets_winning_location_and_project() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let host = fx.project("rx-repo").await?;
    let vendored = fx.project("rx-lib").await?;
    let repo = fx.location(host, &fx.root("rx/repo")).await?;
    let session = fx
        .located(&fx.root("rx/repo/vendor/lib/x"), host, repo, "location")
        .await?;
    let stays = fx
        .located(&fx.root("rx/repo/src"), host, repo, "location")
        .await?;
    fx.requests(session, 2).await?;

    let lib = added(
        fx.handle
            .add_location(vendored, fx.machine, &fx.root("rx/repo/vendor/lib"))
            .await?,
    )?;

    assert_eq!(fx.placed(session).await?, at(vendored, lib));
    assert_eq!(fx.request_projects(session).await?, vec![vendored]);
    assert_eq!(fx.placed(stays).await?, at(host, repo));
    Ok(())
}

#[tokio::test]
async fn replace_second_run_proposes_zero() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let host = fx.project("r2-repo").await?;
    let nested = fx.project("r2-sub").await?;
    let repo = fx.location(host, &fx.root("r2/repo")).await?;
    let session = fx
        .located(&fx.root("r2/repo/sub/x"), host, repo, "location")
        .await?;
    let sub = fx.location(nested, &fx.root("r2/repo/sub")).await?;

    let first = fx.handle.replace_local_sessions(true).await?;
    let second = fx.handle.replace_local_sessions(true).await?;

    assert_eq!(first.moved, 1);
    assert_eq!(fx.placed(session).await?, at(nested, sub));
    assert_eq!(second.proposed, 0);
    assert_eq!(second.moved, 0);
    Ok(())
}

#[tokio::test]
async fn replace_skips_session_assigned_by_operator_in_between() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let host = fx.project("rk-repo").await?;
    let nested = fx.project("rk-sub").await?;
    let chosen = fx.project("rk-chosen").await?;
    sqlx::query("UPDATE projects.projects SET custom_name = 'rk-chosen' WHERE id = $1")
        .bind(chosen)
        .execute(fx.handle.pool())
        .await?;
    let repo = fx.location(host, &fx.root("rk/repo")).await?;
    let session = fx
        .located(&fx.root("rk/repo/sub/x"), host, repo, "location")
        .await?;
    let sub = fx.location(nested, &fx.root("rk/repo/sub")).await?;
    let stale = fx.handle.stale_placements(fx.machine).await?;
    assert_eq!(stale.len(), 1);
    assert_eq!(stale[0].expected, Some(sub));

    fx.handle
        .assign_session_project(session, "rk-chosen")
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let mut tx = fx.handle.pool().begin().await?;
    let moved = move_session(
        &mut tx,
        session_id(&fx, session).await?,
        Some(repo),
        Some(sub),
    )
    .await?;
    tx.commit().await?;

    assert!(!moved);
    assert_eq!(
        fx.placed(session).await?,
        Placed {
            project_id: chosen,
            location: None,
            resolution: "operator".to_string(),
        }
    );
    Ok(())
}

#[tokio::test]
async fn add_location_on_other_machine_moves_nothing() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let host = fx.project("ro-repo").await?;
    let nested = fx.project("ro-sub").await?;
    let repo = fx
        .location_on(fx.other_machine, host, &fx.root("ro/repo"))
        .await?;
    let session = fx
        .session_on(
            Some(fx.other_machine),
            Some(&fx.root("ro/repo/sub/x")),
            Some((host, Some(repo), "location")),
        )
        .await?;

    let sub = added(
        fx.handle
            .add_location(nested, fx.other_machine, &fx.root("ro/repo/sub"))
            .await?,
    )?;

    assert_eq!(fx.placed(session).await?, at(host, repo));
    assert!(replacement_pending(&fx, sub).await?);
    Ok(())
}

#[tokio::test]
async fn add_location_leaves_operator_sessions() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("rop-repo").await?;
    let chosen = fx.project("rop-chosen").await?;
    let session = fx
        .session_on(
            Some(fx.machine),
            Some(&fx.root("rop/repo/x")),
            Some((chosen, None, "operator")),
        )
        .await?;

    added(
        fx.handle
            .add_location(project, fx.machine, &fx.root("rop/repo"))
            .await?,
    )?;

    assert_eq!(
        fx.placed(session).await?,
        Placed {
            project_id: chosen,
            location: None,
            resolution: "operator".to_string(),
        }
    );
    Ok(())
}

#[tokio::test]
async fn add_location_leaves_operator_rows_that_carry_a_location() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let host = fx.project("rob-repo").await?;
    let nested = fx.project("rob-sub").await?;
    let repo = fx.location(host, &fx.root("rob/repo")).await?;
    let session = fx
        .located(&fx.root("rob/repo/sub/x"), host, repo, "operator")
        .await?;

    let sub = added(
        fx.handle
            .add_location(nested, fx.machine, &fx.root("rob/repo/sub"))
            .await?,
    )?;

    assert_ne!(Some(sub), fx.placed(session).await?.location);
    assert_eq!(
        fx.placed(session).await?,
        Placed {
            project_id: host,
            location: Some(repo),
            resolution: "operator".to_string(),
        }
    );
    Ok(())
}

#[tokio::test]
async fn replace_under_location_splits_batches_by_request_rows() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let host = fx.project("rb-repo").await?;
    let nested = fx.project("rb-sub").await?;
    let repo = fx.location(host, &fx.root("rb/repo")).await?;
    let mut sessions = Vec::new();
    for n in 0..3 {
        let session = fx
            .located(
                &fx.root(&format!("rb/repo/sub/{n}")),
                host,
                repo,
                "location",
            )
            .await?;
        fx.requests(session, BATCH_REQUEST_ROWS / 2 + 1).await?;
        sessions.push(session);
    }
    let sub = fx.location(nested, &fx.root("rb/repo/sub")).await?;

    let report = fx.handle.replace_under_location(sub).await?;

    assert_eq!(report.proposed, 3);
    assert_eq!(report.moved, 3);
    assert_eq!(report.transactions, 3);
    for session in sessions {
        assert_eq!(fx.placed(session).await?, at(nested, sub));
        assert_eq!(fx.request_projects(session).await?, vec![nested]);
    }
    Ok(())
}

#[tokio::test]
async fn remote_registration_is_replaced_only_by_owning_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let host = fx.project("rr-repo").await?;
    let nested = fx.project("rr-sub").await?;
    let repo = fx
        .location_on(fx.other_machine, host, &fx.root("rr/repo"))
        .await?;
    let session = fx
        .session_on(
            Some(fx.other_machine),
            Some(&fx.root("rr/repo/sub/x")),
            Some((host, Some(repo), "location")),
        )
        .await?;
    let sub = added(
        fx.handle
            .add_location(nested, fx.other_machine, &fx.root("rr/repo/sub"))
            .await?,
    )?;
    assert_eq!(fx.handle.resume_pending_replacements().await?, 0);
    assert_eq!(fx.placed(session).await?, at(host, repo));

    let owner = fx.second_handle(fx.other_machine).await?;
    let done = owner.resume_pending_replacements().await?;

    assert_eq!(done, 1);
    assert_eq!(fx.placed(session).await?, at(nested, sub));
    assert!(!replacement_pending(&fx, sub).await?);
    Ok(())
}

#[tokio::test]
async fn replace_container_session_without_winner_is_replaced_or_unresolved() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let outer = fx.project("rw-box").await?;
    let inner = fx.project("rw-inner").await?;
    let container = fx.location(outer, &fx.root("rw/box")).await?;
    let stray = fx
        .located(&fx.root("rw/box/stray/x"), outer, container, "location")
        .await?;
    let held = fx
        .located(&fx.root("rw/box/inner/y"), outer, container, "location")
        .await?;
    fx.requests(stray, 2).await?;
    let inner_location = fx.location(inner, &fx.root("rw/box/inner")).await?;

    let report = fx.handle.replace_local_sessions(true).await?;

    assert_eq!(report.moved, 2);
    assert_eq!(report.unresolved, 1);
    assert_eq!(
        fx.placed(stray).await?,
        Placed {
            project_id: fx.sentinel,
            location: None,
            resolution: "unresolved".to_string(),
        }
    );
    assert_eq!(fx.request_projects(stray).await?, vec![fx.sentinel]);
    assert_eq!(fx.placed(held).await?, at(inner, inner_location));
    let breakdown = fx
        .handle
        .session_breakdown(
            Some(fx.machine),
            Utc::now() - Duration::hours(1),
            Utc::now() + Duration::hours(1),
        )
        .await?;
    let misplaced: i64 = breakdown
        .iter()
        .filter(|row| row.bucket == "located" && row.reason == "misplaced")
        .map(|row| row.sessions)
        .sum();
    assert_eq!(misplaced, 0);
    Ok(())
}

#[tokio::test]
async fn replace_keeps_inherited_scratchpad_location() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("sp-repo").await?;
    let repo = fx.location(project, &fx.root("sp/repo")).await?;
    let parent = fx
        .located(&fx.root("sp/repo"), project, repo, "location")
        .await?;
    let cwd = format!("/home/x/.claude/.cache/tmp/claude-1000/-proj/{parent}/scratchpad/y");
    let child = fx.located(&cwd, project, repo, "location").await?;

    let stale = fx.handle.stale_placements(fx.machine).await?;
    fx.handle.replace_local_sessions(true).await?;

    assert!(stale.iter().all(|row| row.session_uuid != child));
    assert_eq!(fx.placed(child).await?, at(project, repo));
    assert_eq!(fx.placed(parent).await?, at(project, repo));
    Ok(())
}

#[tokio::test]
async fn replace_keeps_machine_home_descendant() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let home = format!("/home/fixture-{}", Uuid::new_v4().simple());
    let location = fx
        .handle
        .ensure_home_location(fx.machine, &home)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no machine home location"))?;
    let home_project: i64 =
        sqlx::query_scalar("SELECT project_id FROM projects.locations WHERE location_uuid = $1")
            .bind(location)
            .fetch_one(fx.handle.pool())
            .await?;
    let session = fx
        .located(
            &format!("{home}/notes/x"),
            home_project,
            location,
            "location",
        )
        .await?;

    let stale = fx.handle.stale_placements(fx.machine).await?;
    fx.handle.replace_local_sessions(true).await?;

    assert!(stale.iter().all(|row| row.session_uuid != session));
    assert_eq!(fx.placed(session).await?, at(home_project, location));
    Ok(())
}
