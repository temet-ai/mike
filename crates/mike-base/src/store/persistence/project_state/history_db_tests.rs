use uuid::Uuid;

use super::fixture::Fixture;

async fn has_remote(fx: &Fixture, location: Uuid, url: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE projects.locations SET origin_url = $2 WHERE location_uuid = $1")
        .bind(location)
        .bind(url)
        .execute(fx.handle.pool())
        .await?;
    Ok(())
}

async fn known_since(
    fx: &Fixture,
    location: Uuid,
) -> anyhow::Result<Vec<(String, chrono::DateTime<chrono::Utc>)>> {
    Ok(sqlx::query_as(
        "SELECT remote, first_known_at FROM projects.location_origins
          WHERE location_uuid = $1 ORDER BY remote",
    )
    .bind(location)
    .fetch_all(fx.handle.pool())
    .await?)
}

async fn former_roots(fx: &Fixture, location: Uuid) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT root_path FROM projects.location_former_roots WHERE location_uuid = $1
          ORDER BY root_path COLLATE \"C\"",
    )
    .bind(location)
    .fetch_all(fx.handle.pool())
    .await?)
}

async fn location_row(fx: &Fixture, location: Uuid) -> anyhow::Result<(Uuid, String)> {
    Ok(sqlx::query_as(
        "SELECT machine_uuid, root_path FROM projects.locations WHERE location_uuid = $1",
    )
    .bind(location)
    .fetch_one(fx.handle.pool())
    .await?)
}

async fn select_on(fx: &Fixture, machine: Uuid, selector: &str) -> anyhow::Result<i64> {
    fx.handle
        .select_project_id(selector, Some(machine))
        .await
        .map_err(|error| anyhow::anyhow!("{selector}: {error}"))
}

#[tokio::test]
async fn plain_sql_root_update_records_former_root() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("hist-root").await?;
    let location = fx.location(project, &fx.root("h/one")).await?;

    sqlx::query("UPDATE projects.locations SET root_path = $2 WHERE location_uuid = $1")
        .bind(location)
        .bind(format!("{}/", fx.root("h/two")))
        .execute(fx.handle.pool())
        .await?;
    assert_eq!(former_roots(&fx, location).await?, vec![fx.root("h/one")]);

    sqlx::query("UPDATE projects.locations SET root_path = $2 WHERE location_uuid = $1")
        .bind(location)
        .bind(fx.root("h/one"))
        .execute(fx.handle.pool())
        .await?;
    assert_eq!(former_roots(&fx, location).await?, vec![fx.root("h/two")]);
    Ok(())
}

#[tokio::test]
async fn plain_sql_rename_records_former_name() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("hist-name").await?;
    let rename = |name: &'static str| {
        sqlx::query("UPDATE projects.projects SET custom_name = $2 WHERE id = $1")
            .bind(project)
            .bind(name)
    };
    rename("first").execute(fx.handle.pool()).await?;
    rename("second").execute(fx.handle.pool()).await?;

    let names: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM projects.project_former_names WHERE project_id = $1 ORDER BY name COLLATE \"C\"",
    )
    .bind(project)
    .fetch_all(fx.handle.pool())
    .await?;
    assert_eq!(names, vec![fx.root("hist-name"), "first".to_string()]);
    Ok(())
}

#[tokio::test]
async fn move_checkout_with_nested_location_keeps_uuids_and_former_roots() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let checkout_project = fx.project("hist-checkout").await?;
    let nested_project = fx.project("hist-nested").await?;
    let checkout = fx.location(checkout_project, &fx.root("mc/co")).await?;
    let nested = fx
        .location(nested_project, &fx.root("mc/co/nested"))
        .await?;

    let moved = fx
        .handle
        .move_location(checkout, &fx.root("mc/moved"))
        .await?;

    assert_eq!(moved.moved.len(), 2);
    assert_eq!(location_row(&fx, checkout).await?.1, fx.root("mc/moved"));
    assert_eq!(
        location_row(&fx, nested).await?.1,
        fx.root("mc/moved/nested")
    );
    assert_eq!(former_roots(&fx, checkout).await?, vec![fx.root("mc/co")]);
    assert_eq!(
        former_roots(&fx, nested).await?,
        vec![fx.root("mc/co/nested")]
    );
    assert_eq!(
        select_on(&fx, fx.machine, &fx.root("mc/co")).await?,
        checkout_project
    );
    assert_eq!(
        select_on(&fx, fx.machine, &fx.root("mc/co/nested")).await?,
        nested_project
    );
    Ok(())
}

#[tokio::test]
async fn machine_merge_without_collision_keeps_former_root_resolvable() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("hist-merge").await?;
    let location = fx
        .location_on(fx.other_machine, project, &fx.root("mm/old"))
        .await?;
    fx.handle
        .move_location(location, &fx.root("mm/new"))
        .await?;

    fx.handle
        .merge_machine_identity(fx.other_machine, fx.machine, "host")
        .await?;

    assert_eq!(location_row(&fx, location).await?.0, fx.machine);
    assert_eq!(
        select_on(&fx, fx.machine, &fx.root("mm/old")).await?,
        project
    );
    assert!(
        fx.handle
            .select_project_id(&fx.root("mm/old"), Some(fx.other_machine))
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn machine_merge_repoints_parent_former_roots_and_rearms_replacement() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("hist-collide").await?;
    let loser = fx
        .location_on(fx.other_machine, project, &fx.root("mr/co-old"))
        .await?;
    sqlx::query(
        "UPDATE projects.locations SET root_path = $2, last_seen = now() - interval '1 hour'
          WHERE location_uuid = $1",
    )
    .bind(loser)
    .bind(fx.root("mr/co"))
    .execute(fx.handle.pool())
    .await?;
    let winner = fx.location(project, &fx.root("mr/co")).await?;
    has_remote(&fx, loser, "git@host.net:o/old.git").await?;
    has_remote(&fx, loser, "git@host.net:o/new.git").await?;
    has_remote(&fx, winner, "https://host.net/o/new").await?;
    let first_known = known_since(&fx, loser).await?;
    let child = fx
        .location_on(fx.other_machine, project, &fx.root("mr/co/wt"))
        .await?;
    sqlx::query("UPDATE projects.locations SET parent_location_uuid = $2 WHERE location_uuid = $1")
        .bind(child)
        .bind(loser)
        .execute(fx.handle.pool())
        .await?;

    fx.handle
        .merge_machine_identity(fx.other_machine, fx.machine, "host")
        .await?;

    let (parent, machine, pending): (Option<Uuid>, Uuid, bool) = sqlx::query_as(
        "SELECT parent_location_uuid, machine_uuid, replacement_done_at IS NULL
           FROM projects.locations WHERE location_uuid = $1",
    )
    .bind(child)
    .fetch_one(fx.handle.pool())
    .await?;
    assert_eq!(parent, Some(winner));
    assert_eq!(machine, fx.machine);
    assert!(pending);
    let loser_left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM projects.locations WHERE location_uuid = $1")
            .bind(loser)
            .fetch_one(fx.handle.pool())
            .await?;
    assert_eq!(loser_left, 0);
    assert_eq!(former_roots(&fx, winner).await?, vec![fx.root("mr/co-old")]);
    assert_eq!(
        known_since(&fx, winner).await?,
        first_known,
        "the surviving folder knows every remote since the time the first of the two did"
    );
    assert_eq!(
        select_on(&fx, fx.machine, &fx.root("mr/co-old")).await?,
        project
    );
    Ok(())
}
