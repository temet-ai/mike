use uuid::Uuid;

use super::{ProjectListRow, list_projects};
use crate::store::persistence::project_state::fixture::Fixture;

async fn listed(fx: &Fixture, project_id: i64) -> anyhow::Result<ProjectListRow> {
    list_projects(fx.handle.pool())
        .await?
        .into_iter()
        .find(|row| row.project_id == project_id)
        .ok_or_else(|| anyhow::anyhow!("project {project_id} is not in the list"))
}

#[tokio::test]
async fn list_projects_matched_by_repositories_carries_its_name_and_present_folder()
-> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx
        .handle
        .define_knowledge_project("harbour-works", Uuid::new_v4())
        .await?;
    for root in ["/srv/rk-old/harbour-works", "/srv/rk-new/harbour-works"] {
        fx.handle.add_location(project.id, fx.machine, root).await?;
    }
    sqlx::query(
        "UPDATE projects.locations
            SET gone_at = now(), last_seen = now() + interval '1 hour'
          WHERE project_id = $1 AND root_path = '/srv/rk-old/harbour-works'",
    )
    .bind(project.id)
    .execute(fx.handle.pool())
    .await?;

    let row = listed(&fx, project.id).await?;

    assert!(row.project_path.starts_with("mike:"));
    assert_eq!(row.display_name, "harbour-works");
    assert_eq!(row.root_path.as_deref(), Some("/srv/rk-new/harbour-works"));
    assert_eq!(row.machine_name, Some(machine_name(&fx).await?));
    assert_eq!(row.home_of, None);
    Ok(())
}

#[tokio::test]
async fn list_projects_machines_own_project_names_its_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let location = fx
        .handle
        .ensure_home_location(fx.machine, "/home/u")
        .await?;
    let project: i64 =
        sqlx::query_scalar("SELECT project_id FROM projects.locations WHERE location_uuid = $1")
            .bind(location)
            .fetch_one(fx.handle.pool())
            .await?;

    let row = listed(&fx, project).await?;

    assert_eq!(row.home_of, Some(fx.machine));
    assert_eq!(row.machine_name, Some(machine_name(&fx).await?));
    Ok(())
}

async fn machine_name(fx: &Fixture) -> anyhow::Result<String> {
    Ok(
        sqlx::query_scalar("SELECT name FROM projects.machines WHERE machine_uuid = $1")
            .bind(fx.machine)
            .fetch_one(fx.handle.pool())
            .await?,
    )
}
