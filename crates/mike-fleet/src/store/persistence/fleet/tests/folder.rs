use std::path::Path;
use std::process::Command;

use crate::store::persistence::fleet_repo::FleetPersist as _;
use uuid::Uuid;

use super::{Fixture, fixture, new_fleet};
use crate::store::persistence::fleet::FleetRow;
use crate::store::persistence::project_state::mark_scope_writer;
use crate::store::persistence::test_support::{seed_machine, seed_project};

async fn location(f: &Fixture, project: i64, machine: Uuid, root: &str) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now()) RETURNING location_uuid",
    )
    .bind(project)
    .bind(machine)
    .bind(root)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn fleet_at(
    f: &Fixture,
    slug: &str,
    project: i64,
    location: Uuid,
) -> anyhow::Result<FleetRow> {
    let mut tx = f.handle.pool().begin().await?;
    mark_scope_writer(&mut tx).await?;
    sqlx::query(
        "INSERT INTO launch.fleets (slug, project_id, location_uuid, definition, missing)
         VALUES ($1, $2, $3, '{}', '[]')",
    )
    .bind(slug)
    .bind(project)
    .bind(location)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    f.handle
        .fleet()
        .find_fleet(slug)
        .await?
        .ok_or_else(|| anyhow::anyhow!("fleet {slug} was not stored"))
}

async fn refusal(f: &Fixture, row: &FleetRow) -> anyhow::Result<String> {
    let fleets = f.handle.fleet();
    let Err(folder) = fleets.fleet_folder(row).await else {
        anyhow::bail!("fleet {} got a folder on this machine", row.slug);
    };
    let Err(checkout) = fleets.checkout_folder(row, row.location_uuid).await else {
        anyhow::bail!("fleet {} got a checkout on this machine", row.slug);
    };
    assert_eq!(folder.to_string(), checkout.to_string());
    Ok(folder.to_string())
}

#[tokio::test]
async fn fleet_folder_refuses_location_on_other_machine_naming_project_and_local_locations()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let Some(host) = f.handle.host_machine() else {
        anyhow::bail!("the test handle has no host machine");
    };
    let other = seed_machine(f.handle.pool(), Uuid::new_v4()).await?;
    let base = format!("/srv/fleet-folder-{}", Uuid::new_v4().simple());
    let project = seed_project(f.handle.pool(), &format!("{base}/app")).await?;
    let away = location(&f, project, other, "/Users/someone/app").await?;
    location(&f, project, host, &format!("{base}/app")).await?;
    location(&f, project, host, &format!("{base}/app-wt")).await?;
    let row = fleet_at(&f, "abroad", project, away).await?;
    let text = refusal(&f, &row).await?;
    assert!(text.contains("`abroad`"), "{text}");
    assert!(
        text.contains(&format!("{base}/app, {base}/app-wt")),
        "{text}"
    );
    assert!(text.contains(&format!("project {project}")), "{text}");
    assert!(!text.contains("/Users/someone/app"), "{text}");

    let lonely = seed_project(f.handle.pool(), &format!("{base}/lonely")).await?;
    let lonely_away = location(&f, lonely, other, "/Users/someone/lonely").await?;
    let row = fleet_at(&f, "lonely", lonely, lonely_away).await?;
    let text = refusal(&f, &row).await?;
    assert!(text.contains("`lonely`"), "{text}");
    assert!(text.contains(&format!("project {lonely}")), "{text}");
    assert!(
        text.contains("has no live location on this machine"),
        "{text}"
    );
    f.db.cleanup().await
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let status = Command::new("git").args(args).current_dir(dir).status()?;
    anyhow::ensure!(status.success(), "git {args:?} failed in {}", dir.display());
    Ok(())
}

#[tokio::test]
async fn define_fleet_adds_location_for_git_checkout_and_refuses_plain_folder() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let dir = tempfile::Builder::new()
        .prefix("mike-fleet-define-")
        .tempdir_in("/var/tmp")?;
    let checkout = dir.path().join("checkout");
    let plain = dir.path().join("plain");
    std::fs::create_dir_all(&checkout)?;
    std::fs::create_dir_all(&plain)?;
    git(&checkout, &["init", "-q"])?;
    let origin = format!(
        "https://example.invalid/mike-tests/fleet-{}.git",
        Uuid::new_v4()
    );
    git(&checkout, &["remote", "add", "origin", &origin])?;
    let checkout = checkout.to_string_lossy().into_owned();
    let plain = plain.to_string_lossy().into_owned();

    let fleets = f.handle.fleet();
    let row = fleets
        .insert_fleet(&new_fleet("checkout", &checkout))
        .await?;
    let Some(location) = row.location_uuid else {
        anyhow::bail!("the fleet at {checkout} got no location");
    };
    assert!(row.project_id.is_some());
    assert_eq!(row.display_path, checkout);
    let Some(host) = f.handle.host_machine() else {
        anyhow::bail!("the test handle has no host machine");
    };
    assert_eq!(
        fleets.location_root_on(Some(location), host).await?,
        Some(checkout.clone())
    );
    assert_eq!(fleets.fleet_folder(&row).await?, checkout);
    let again = fleets
        .insert_fleet(&new_fleet("checkout-again", &checkout))
        .await?;
    assert_eq!(again.location_uuid, Some(location));

    let Err(refused) = fleets.insert_fleet(&new_fleet("plain", &plain)).await else {
        anyhow::bail!("a fleet was defined at the plain folder {plain}");
    };
    assert!(refused.to_string().contains(&plain), "{refused}");
    assert!(fleets.find_fleet("plain").await?.is_none());
    f.db.cleanup().await
}
