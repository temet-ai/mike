use uuid::Uuid;

use super::tree_fixture::{Fixture, row};

async fn set_location_seen(fx: &Fixture, location: Uuid, offset_secs: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE projects.locations SET last_seen = now() + make_interval(secs => $2)
          WHERE location_uuid = $1",
    )
    .bind(location)
    .bind(offset_secs as f64)
    .execute(fx.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn located_session_with_other_project_fails_at_commit() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("shape-a").await?;
    let other = fx.project("shape-b").await?;
    let location = fx.location(project, &fx.root("shape/a")).await?;
    let session = fx
        .located(&fx.root("shape/a"), project, location, "location")
        .await?;
    let mut tx = fx.handle.pool().begin().await?;
    sqlx::query("UPDATE sessions.sessions SET project_id = $2 WHERE session_uuid = $1")
        .bind(session)
        .bind(other)
        .execute(&mut *tx)
        .await?;
    assert!(tx.commit().await.is_err());
    Ok(())
}

#[tokio::test]
async fn located_session_with_other_machine_fails_at_commit() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("shape-m").await?;
    let location = fx.location(project, &fx.root("shape/m")).await?;
    let session = fx
        .located(&fx.root("shape/m"), project, location, "location")
        .await?;
    let mut tx = fx.handle.pool().begin().await?;
    sqlx::query("UPDATE sessions.sessions SET machine_uuid = $2 WHERE session_uuid = $1")
        .bind(session)
        .bind(fx.other_machine)
        .execute(&mut *tx)
        .await?;
    assert!(tx.commit().await.is_err());
    Ok(())
}

#[tokio::test]
async fn location_project_change_without_moving_sessions_fails_at_commit() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("shape-l").await?;
    let other = fx.project("shape-l2").await?;
    let location = fx.location(project, &fx.root("shape/l")).await?;
    fx.located(&fx.root("shape/l"), project, location, "location")
        .await?;
    let mut tx = fx.handle.pool().begin().await?;
    sqlx::query("UPDATE projects.locations SET project_id = $2 WHERE location_uuid = $1")
        .bind(location)
        .bind(other)
        .execute(&mut *tx)
        .await?;
    assert!(tx.commit().await.is_err());
    Ok(())
}

#[tokio::test]
async fn project_merge_with_located_sessions_commits_and_repoints_requests() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let source = fx.project("merge-src").await?;
    let target = fx.project("merge-dst").await?;
    let location = fx.location(source, &fx.root("merge/src")).await?;
    let session = fx
        .located(&fx.root("merge/src"), source, location, "location")
        .await?;
    fx.requests(session, 2).await?;
    let mut tx = fx.handle.pool().begin().await?;
    for statement in [
        "UPDATE sessions.sessions SET project_id = $2 WHERE project_id = $1",
        "UPDATE requests.requests SET project_id = $2 WHERE project_id = $1",
        "UPDATE projects.locations SET project_id = $2 WHERE project_id = $1",
    ] {
        sqlx::query(statement)
            .bind(source)
            .bind(target)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let found = row(&fx, session).await?;
    assert_eq!(found.as_ref().map(|r| r.project_id), Some(target));
    assert_eq!(found.and_then(|r| r.location_uuid), Some(location));
    assert_eq!(fx.request_projects(session).await?, vec![target]);
    Ok(())
}

#[tokio::test]
async fn machine_merge_moves_located_session_machine_with_location() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("mm-located").await?;
    let location = fx
        .location_on(fx.other_machine, project, &fx.root("mm/located"))
        .await?;
    let session = fx
        .session_on(
            Some(fx.other_machine),
            Some(&fx.root("mm/located")),
            Some((project, Some(location), "location")),
        )
        .await?;
    fx.handle
        .merge_machine_identity(fx.other_machine, fx.machine, "merged-host")
        .await?;
    let found = row(&fx, session).await?;
    assert_eq!(
        found.as_ref().and_then(|r| r.machine_uuid),
        Some(fx.machine)
    );
    assert_eq!(found.and_then(|r| r.location_uuid), Some(location));
    Ok(())
}

#[tokio::test]
async fn machine_merge_moves_unlocated_session_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = fx
        .session_on(Some(fx.other_machine), Some("/srv/unlocated"), None)
        .await?;
    fx.handle
        .merge_machine_identity(fx.other_machine, fx.machine, "merged-host")
        .await?;
    assert_eq!(
        row(&fx, session).await?.and_then(|r| r.machine_uuid),
        Some(fx.machine)
    );
    Ok(())
}

#[tokio::test]
async fn machine_merge_collision_with_other_project_moves_session_and_requests()
-> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let legacy_project = fx.project("mm-legacy").await?;
    let current_project = fx.project("mm-current").await?;
    let root = fx.root("mm/shared");
    let loser = fx
        .location_on(fx.other_machine, legacy_project, &root)
        .await?;
    let winner = fx.location_on(fx.machine, current_project, &root).await?;
    set_location_seen(&fx, loser, -60).await?;
    let session = fx
        .session_on(
            Some(fx.other_machine),
            Some(&root),
            Some((legacy_project, Some(loser), "location")),
        )
        .await?;
    fx.requests(session, 2).await?;
    let report = fx
        .handle
        .merge_machine_identity(fx.other_machine, fx.machine, "merged-host")
        .await?;
    assert_eq!(report.sessions_repointed, 1);
    let found = row(&fx, session).await?;
    assert_eq!(found.as_ref().and_then(|r| r.location_uuid), Some(winner));
    assert_eq!(
        found.as_ref().and_then(|r| r.machine_uuid),
        Some(fx.machine)
    );
    assert_eq!(found.map(|r| r.project_id), Some(current_project));
    assert_eq!(fx.request_projects(session).await?, vec![current_project]);
    Ok(())
}

#[tokio::test]
async fn machine_merge_collision_deletes_location_with_sessions_commits() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("mm-same").await?;
    let root = fx.root("mm/same");
    let loser = fx.location_on(fx.other_machine, project, &root).await?;
    let winner = fx.location_on(fx.machine, project, &root).await?;
    set_location_seen(&fx, loser, -60).await?;
    let session = fx
        .session_on(
            Some(fx.other_machine),
            Some(&root),
            Some((project, Some(loser), "location")),
        )
        .await?;
    fx.handle
        .merge_machine_identity(fx.other_machine, fx.machine, "merged-host")
        .await?;
    let found = row(&fx, session).await?;
    assert_eq!(found.as_ref().and_then(|r| r.location_uuid), Some(winner));
    assert_eq!(found.and_then(|r| r.machine_uuid), Some(fx.machine));
    let gone: i64 =
        sqlx::query_scalar("SELECT count(*) FROM projects.locations WHERE location_uuid = $1")
            .bind(loser)
            .fetch_one(fx.handle.pool())
            .await?;
    assert_eq!(gone, 0);
    Ok(())
}

#[tokio::test]
async fn pre_630_merge_order_commits() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = fx
        .session_on(Some(fx.other_machine), Some("/srv/pre-630"), None)
        .await?;
    let mut tx = fx.handle.pool().begin().await?;
    sqlx::query("DELETE FROM projects.machine_capabilities WHERE machine_uuid = $1")
        .bind(fx.other_machine)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM projects.machines WHERE machine_uuid = $1")
        .bind(fx.other_machine)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE sessions.sessions SET machine_uuid = $2 WHERE machine_uuid = $1")
        .bind(fx.other_machine)
        .bind(fx.machine)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    assert_eq!(
        row(&fx, session).await?.and_then(|r| r.machine_uuid),
        Some(fx.machine)
    );
    Ok(())
}

#[tokio::test]
async fn located_session_without_machine_is_refused() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("fill").await?;
    let location = fx
        .location_on(fx.other_machine, project, &fx.root("fill"))
        .await?;
    let session = fx.session_on(None, Some(&fx.root("fill")), None).await?;
    let written = sqlx::query(
        "UPDATE sessions.sessions SET location_uuid = $2, project_id = $3, project_resolution = 'location'
          WHERE session_uuid = $1",
    )
    .bind(session)
    .bind(location)
    .bind(project)
    .execute(fx.handle.pool())
    .await;
    let Err(sqlx::Error::Database(error)) = written else {
        anyhow::bail!("a located session with no machine was written: {written:?}");
    };
    assert_eq!(error.code().as_deref(), Some("23514"));
    assert_eq!(error.constraint(), Some("sessions_located_has_machine"));
    assert_eq!(row(&fx, session).await?.and_then(|r| r.location_uuid), None);
    Ok(())
}

#[tokio::test]
async fn moving_a_session_without_machine_takes_its_location_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("take").await?;
    let location = fx
        .location_on(fx.other_machine, project, &fx.root("take"))
        .await?;
    let session = fx.session_on(None, Some(&fx.root("take")), None).await?;
    let placed = fx.handle.place_session_at(session, location).await?;
    assert_eq!(placed.and_then(|p| p.location_uuid), Some(location));
    let found = row(&fx, session).await?;
    assert_eq!(
        found.as_ref().and_then(|r| r.machine_uuid),
        Some(fx.other_machine)
    );
    assert_eq!(found.and_then(|r| r.location_uuid), Some(location));
    Ok(())
}

#[tokio::test]
async fn validate_migrations_repair_rows_written_before_keys() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    super::shape_migration_tests::drop_keys(&fx).await?;
    let rows = super::shape_migration_tests::seed_broken_rows(&fx).await?;
    super::shape_migration_tests::run_key_migrations(&fx).await?;
    super::shape_migration_tests::assert_repaired(&fx, &rows).await?;
    super::shape_migration_tests::project_mismatch_raises(&fx).await
}
