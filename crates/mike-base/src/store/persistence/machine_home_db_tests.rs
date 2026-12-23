use uuid::Uuid;

use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::project_state::{PlacementSource, is_transient_folder};
use crate::workspace::home_folder::host_home;

#[tokio::test]
async fn ensure_home_location_names_the_project_after_the_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;

    let first = fx
        .handle
        .ensure_home_location(fx.machine, "/home/u/")
        .await?;
    let again = fx
        .handle
        .ensure_home_location(fx.machine, "/home/u")
        .await?;

    assert!(first.is_some());
    assert_eq!(first, again);
    let (path, name): (String, String) = sqlx::query_as(
        "SELECT p.project_path, p.display_name FROM projects.locations l
           JOIN projects.projects p ON p.id = l.project_id WHERE l.location_uuid = $1",
    )
    .bind(first)
    .fetch_one(fx.handle.pool())
    .await?;
    let machine_name: String =
        sqlx::query_scalar("SELECT name FROM projects.machines WHERE machine_uuid = $1")
            .bind(fx.machine)
            .fetch_one(fx.handle.pool())
            .await?;
    assert_eq!(path, format!("machine:{}", fx.machine));
    assert_eq!(name, format!("{machine_name} home"));
    Ok(())
}

#[tokio::test]
async fn ensure_home_location_unknown_machine_is_none() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let placed = fx
        .handle
        .ensure_home_location(Uuid::new_v4(), "/home/u")
        .await?;
    assert!(placed.is_none());
    Ok(())
}

#[tokio::test]
async fn place_session_under_home_takes_the_machine_home_location() -> anyhow::Result<()> {
    let Some(home) = host_home().map(|home| home.to_string_lossy().into_owned()) else {
        return Ok(());
    };
    if is_transient_folder(&home) {
        return Ok(());
    }
    let fx = Fixture::new().await?;
    let cwd = format!("{home}/ps-home-{}/notes", Uuid::new_v4().simple());
    let session = fx.unresolved(&cwd).await?;

    let placed = fx
        .handle
        .place_session(session, &cwd)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no placement under the home folder"))?;

    let home_location = fx
        .handle
        .location_at(fx.machine, &home)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no machine home location"))?;
    assert_eq!(placed.source, PlacementSource::Home);
    assert_eq!(placed.location_uuid, Some(home_location));
    let row = fx.placed(session).await?;
    assert_eq!(row.location, Some(home_location));
    assert_eq!(row.resolution, "location");
    Ok(())
}

#[tokio::test]
async fn place_session_under_a_home_folder_of_projects_stays_unresolved() -> anyhow::Result<()> {
    let Some(home) = host_home().map(|home| home.to_string_lossy().into_owned()) else {
        return Ok(());
    };
    if is_transient_folder(&home) {
        return Ok(());
    }
    let fx = Fixture::new().await?;
    let top = format!("{home}/ps-home-{}", Uuid::new_v4().simple());
    let repo = fx.project("home-repo").await?;
    fx.location(repo, &format!("{top}/repo")).await?;
    let cwd = format!("{top}/other");
    let session = fx.unresolved(&cwd).await?;

    let placed = fx.handle.place_session(session, &cwd).await?;

    assert!(placed.is_none());
    let row = fx.placed(session).await?;
    assert_eq!(row.location, None);
    assert_eq!(row.resolution, "unresolved");
    Ok(())
}

#[tokio::test]
async fn place_session_in_an_eval_worktree_that_is_gone_stays_out_of_the_machine_home()
-> anyhow::Result<()> {
    let Some(home) = host_home().map(|home| home.to_string_lossy().into_owned()) else {
        return Ok(());
    };
    if is_transient_folder(&home) {
        return Ok(());
    }
    let fx = Fixture::new().await?;
    let placed_home = fx.handle.ensure_home_location(fx.machine, &home).await?;
    assert!(placed_home.is_some());
    let gone = Uuid::new_v4().simple();
    let cwd = format!("{home}/.local/state/temet-work-eval/state/worktrees/{gone}/1");
    let session = fx.unresolved(&cwd).await?;

    let placed = fx.handle.place_session(session, &cwd).await?;

    assert!(placed.is_none());
    assert_eq!(fx.placed(session).await?.location, None);
    let hour = chrono::Duration::hours(1);
    let now = chrono::Utc::now();
    let rows = fx
        .handle
        .session_breakdown(Some(fx.machine), now - hour, now + hour)
        .await?;
    let reasons: Vec<&str> = rows.iter().map(|row| row.reason.as_str()).collect();
    assert_eq!(reasons, ["other"]);
    Ok(())
}

#[tokio::test]
async fn stale_placements_home_rule_keeps_home_cwds_and_drops_project_folders() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let home = format!("/home/fixture-{}", Uuid::new_v4().simple());
    let trainer = fx.project("trainer-core").await?;
    fx.location(trainer, &format!("{home}/projects/trainer/core"))
        .await?;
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
    let mut sessions = Vec::new();
    for cwd in [
        format!("{home}/.config/hypr"),
        home.clone(),
        format!("{home}/projects/trainer"),
        format!("{home}/.cache/uv"),
        format!("{home}/.local/state/temet-work-eval/state/worktrees/gone/1"),
    ] {
        sessions.push(fx.located(&cwd, home_project, location, "location").await?);
    }
    let [config, root, projects, cache, eval] = sessions[..] else {
        anyhow::bail!("five sessions expected");
    };

    let stale: Vec<Uuid> = fx
        .handle
        .stale_placements(fx.machine)
        .await?
        .into_iter()
        .map(|row| row.session_uuid)
        .collect();

    assert!(!stale.contains(&config));
    assert!(!stale.contains(&root));
    assert!(stale.contains(&projects));
    assert!(stale.contains(&cache));
    assert!(stale.contains(&eval));
    Ok(())
}
