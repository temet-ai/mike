use uuid::Uuid;

use super::admit::{SightedVia, admit};
use super::place::SessionRef;
use super::tree_fixture::{Fixture, Repo, locations_at, registration, row, sighting};
use crate::store::persistence::PersistError;
use crate::store::persistence::runtime::identity_budget::{self, ObservationLimits};
use crate::workspace::RegisteredVia;

fn refusing_limits() -> ObservationLimits {
    ObservationLimits {
        max_rows: 0,
        max_bytes: 0,
        ..ObservationLimits::default()
    }
}

async fn xmin(fx: &Fixture, session: Uuid) -> anyhow::Result<String> {
    Ok(
        sqlx::query_scalar("SELECT xmin::text FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn registration_sighting_without_request_has_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let cwd = fx.root("hook-only");
    fx.handle
        .register_workspace_session(registration(session, &cwd))
        .await?;
    let found = row(&fx, session).await?;
    assert_eq!(found.and_then(|r| r.machine_uuid), Some(fx.machine));
    Ok(())
}

#[tokio::test]
async fn runtime_notebook_and_dispatch_sightings_have_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let runtime = Uuid::new_v4();
    fx.handle.ensure_runtime_session(runtime).await?;
    let dispatch = Uuid::new_v4();
    fx.handle
        .create_instances_for_dispatches(&dispatch.to_string())
        .await?;
    let notebook = Uuid::new_v4();
    let mut conn = fx.handle.pool().acquire().await?;
    let admitted = admit(&mut conn, &sighting(&fx, notebook, SightedVia::Notebook)).await?;
    assert!(admitted.created);
    for session in [runtime, dispatch, notebook] {
        let found = row(&fx, session).await?;
        assert_eq!(
            found.and_then(|r| r.machine_uuid),
            Some(fx.machine),
            "{session}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn admit_on_complete_row_writes_nothing() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let seen = sighting(&fx, session, SightedVia::Capture).with_cwd(Some("/srv/complete"));
    let mut conn = fx.handle.pool().acquire().await?;
    let first = admit(&mut conn, &seen).await?;
    let before = xmin(&fx, session).await?;
    let again = admit(&mut conn, &seen).await?;
    assert!(first.created);
    assert!(!again.created);
    assert_eq!(again.session_id, first.session_id);
    assert_eq!(
        xmin(&fx, session).await?,
        before,
        "a complete row was written"
    );
    Ok(())
}

#[tokio::test]
async fn admit_fills_machine_on_old_row() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = fx.session_on(None, None, None).await?;
    let mut conn = fx.handle.pool().acquire().await?;
    let admitted = admit(&mut conn, &sighting(&fx, session, SightedVia::Capture)).await?;
    assert!(!admitted.created);
    assert_eq!(admitted.machine_uuid, Some(fx.machine));
    assert_eq!(
        row(&fx, session).await?.and_then(|r| r.machine_uuid),
        Some(fx.machine)
    );
    Ok(())
}

#[tokio::test]
async fn concurrent_sightings_report_created_to_exactly_one() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let capture = sighting(&fx, session, SightedVia::Capture).with_message_count(Some(1));
    let registered = sighting(&fx, session, SightedVia::Registration(RegisteredVia::Hook))
        .with_cwd(Some("/srv/race"));
    let mut first = fx.handle.pool().begin().await?;
    let won = admit(&mut first, &capture).await?;
    let pool = fx.handle.pool().clone();
    let racing = tokio::spawn(async move {
        let mut second = pool.begin().await?;
        let admitted = admit(&mut second, &registered).await?;
        second.commit().await?;
        Ok::<_, PersistError>(admitted)
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    first.commit().await?;
    let lost = racing.await??;
    assert!(won.created);
    assert!(!lost.created);
    assert_eq!(won.session_id, lost.session_id);
    Ok(())
}

#[tokio::test]
async fn admit_never_places() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let repo = Repo::new()?;
    let session = Uuid::new_v4();
    let seen = sighting(&fx, session, SightedVia::Registration(RegisteredVia::Hook))
        .with_cwd(Some(&repo.cwd()));
    let mut tx = fx.handle.pool().begin().await?;
    let admitted = admit(&mut tx, &seen).await?;
    assert!(admitted.created);
    assert_eq!(admitted.location_uuid, None);
    tx.rollback().await?;
    assert_eq!(locations_at(&fx, &repo.root()).await?, 0);
    assert_eq!(row(&fx, session).await?, None);
    assert!(
        fx.handle
            .location_index()
            .locate(&repo.cwd(), None)
            .is_none()
    );
    Ok(())
}

#[tokio::test]
async fn notebook_first_then_registration_places_session() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let repo = Repo::new()?;
    let session = Uuid::new_v4();
    let mut conn = fx.handle.pool().acquire().await?;
    let first = admit(&mut conn, &sighting(&fx, session, SightedVia::Notebook)).await?;
    let second = admit(
        &mut conn,
        &sighting(&fx, session, SightedVia::Registration(RegisteredVia::Hook)),
    )
    .await?;
    drop(conn);
    assert!(first.created);
    assert!(!second.created);
    let registered = fx
        .handle
        .register_workspace_session(registration(session, &repo.cwd()))
        .await?;
    assert!(registered.location_uuid.is_some());
    assert_eq!(registered.root_path.as_deref(), Some(repo.root().as_str()));
    assert_eq!(
        row(&fx, session).await?.and_then(|r| r.location_uuid),
        registered.location_uuid
    );
    Ok(())
}

#[tokio::test]
async fn cwdless_runtime_then_registration_places_session() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let repo = Repo::new()?;
    let session = Uuid::new_v4();
    fx.handle.ensure_runtime_session(session).await?;
    assert_eq!(row(&fx, session).await?.and_then(|r| r.location_uuid), None);
    let registered = fx
        .handle
        .register_workspace_session(registration(session, &repo.cwd()))
        .await?;
    assert!(registered.location_uuid.is_some());
    assert_eq!(
        row(&fx, session).await?.and_then(|r| r.location_uuid),
        registered.location_uuid
    );
    Ok(())
}

#[tokio::test]
async fn refused_runtime_budget_leaves_no_row_and_no_place() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let refused = fx
        .handle
        .ensure_runtime_session_with_limits(session, &refusing_limits())
        .await;
    assert!(refused.is_err());
    assert_eq!(row(&fx, session).await?, None);
    assert_eq!(
        fx.handle.session_place(SessionRef::Uuid(session)).await?,
        None
    );
    Ok(())
}

#[tokio::test]
async fn refused_runtime_budget_after_new_location_leaves_no_session() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("budget-repo").await?;
    let root = fx.root("budget/repo");
    let session = Uuid::new_v4();
    let mut held = fx.handle.pool().begin().await?;
    identity_budget::lock(&mut held).await?;
    let handle = fx.handle.clone();
    let waiting = tokio::spawn(async move {
        handle
            .ensure_runtime_session_with_limits(session, &refusing_limits())
            .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    fx.handle.add_location(project, fx.machine, &root).await?;
    held.rollback().await?;
    assert!(waiting.await?.is_err());
    assert_eq!(row(&fx, session).await?, None);
    Ok(())
}
