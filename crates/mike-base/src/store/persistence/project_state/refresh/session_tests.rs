use super::*;
use crate::store::persistence::project_state::fixture::Fixture;

#[tokio::test]
async fn initial_load_checkpoint_precedes_changes_during_loading() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let before = read_generation(&fx.handle, SESSION_PROJECTS).await?;
    let checkpoint = initial_load(&fx.handle, SESSION_PROJECTS, || async {
        sqlx::query(
            "UPDATE memory.change_generations SET generation = generation + 1 WHERE name = $1",
        )
        .bind(SESSION_PROJECTS)
        .execute(fx.handle.pool())
        .await?;
        Ok(())
    })
    .await?;
    assert_eq!(checkpoint.processed, Some(before));
    assert_eq!(
        read_generation(&fx.handle, SESSION_PROJECTS).await?,
        before + 1
    );
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn durable_generation_repairs_a_missed_session_notification() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let before = fx.project("refresh-before").await?;
    let after = fx.project("refresh-after").await?;
    let session = fx
        .session_on(Some(fx.machine), None, Some((before, None, "operator")))
        .await?;
    let map = SessionPlaceMap::default();
    let mut progress = Progress::new(SESSION_PROJECTS);
    refresh_sessions(&fx.handle, &map, &Drained::default(), &mut progress).await?;
    let applied = progress.processed;
    assert_eq!(map.get(&session.to_string()), Some(before));
    sqlx::query("UPDATE sessions.sessions SET project_id = $2 WHERE session_uuid = $1")
        .bind(session)
        .bind(after)
        .execute(fx.handle.pool())
        .await?;
    progress.reconcile_at = Instant::now();
    refresh_sessions(&fx.handle, &map, &Drained::default(), &mut progress).await?;
    assert_eq!(map.get(&session.to_string()), Some(after));
    assert!(progress.processed > applied);
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn failed_generation_read_keeps_the_snapshot_until_recovery() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let before = fx.project("failure-before").await?;
    let after = fx.project("failure-after").await?;
    let session = fx
        .session_on(Some(fx.machine), None, Some((before, None, "operator")))
        .await?;
    let map = SessionPlaceMap::default();
    let mut progress = Progress::new(SESSION_PROJECTS);
    refresh_sessions(&fx.handle, &map, &Drained::default(), &mut progress).await?;
    let applied = progress.processed;
    let generation: i64 = sqlx::query_scalar(
        "DELETE FROM memory.change_generations WHERE name = $1 RETURNING generation",
    )
    .bind(SESSION_PROJECTS)
    .fetch_one(fx.handle.pool())
    .await?;
    sqlx::query("UPDATE sessions.sessions SET project_id = $2 WHERE session_uuid = $1")
        .bind(session)
        .bind(after)
        .execute(fx.handle.pool())
        .await?;
    progress.reconcile_at = Instant::now();
    assert!(
        refresh_sessions(&fx.handle, &map, &Drained::default(), &mut progress)
            .await
            .is_err()
    );
    assert_eq!(map.get(&session.to_string()), Some(before));
    assert_eq!(progress.processed, applied);
    sqlx::query("INSERT INTO memory.change_generations(name, generation) VALUES ($1, $2)")
        .bind(SESSION_PROJECTS)
        .bind(generation + 1)
        .execute(fx.handle.pool())
        .await?;
    refresh_sessions(&fx.handle, &map, &Drained::default(), &mut progress).await?;
    assert_eq!(map.get(&session.to_string()), Some(after));
    let restarted = SessionPlaceMap::default();
    refresh_sessions(
        &fx.handle,
        &restarted,
        &Drained::default(),
        &mut Progress::new(SESSION_PROJECTS),
    )
    .await?;
    assert_eq!(restarted.get(&session.to_string()), Some(after));
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn deleted_session_is_removed_by_its_pending_scope() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("refresh-deleted").await?;
    let session = fx
        .session_on(Some(fx.machine), None, Some((project, None, "git")))
        .await?;
    let map = SessionPlaceMap::default();
    load_session_projects(&fx.handle, &map).await?;
    let before = read_generation(&fx.handle, SESSION_PROJECTS).await?;
    sqlx::query("DELETE FROM sessions.sessions WHERE session_uuid = $1")
        .bind(session)
        .execute(fx.handle.pool())
        .await?;
    assert!(read_generation(&fx.handle, SESSION_PROJECTS).await? > before);
    let drained = Drained {
        sessions: vec![session.to_string()],
        everything: false,
    };
    sync_dirty_sessions(&fx.handle, &map, &drained).await?;
    assert_eq!(map.get(&session.to_string()), None);
    fx.db.cleanup().await?;
    Ok(())
}
