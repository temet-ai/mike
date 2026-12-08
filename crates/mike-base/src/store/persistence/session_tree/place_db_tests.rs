use super::admit::{SightedVia, admit};
use super::place::SessionRef;
use super::tree_fixture::{Fixture, row, sighting};

#[tokio::test]
async fn session_places_reads_machine_location_and_project() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("places").await?;
    let root = fx.root("places/repo");
    let location = fx.location(project, &root).await?;
    let session = fx.located(&root, project, location, "location").await?;
    let id = row(&fx, session).await?.map(|r| r.id).unwrap_or_default();
    let places = fx.handle.session_places(&[id]).await?;
    assert_eq!(places.len(), 1);
    let place = &places[0];
    assert_eq!(place.session_uuid, session);
    assert_eq!(place.machine_uuid, Some(fx.machine));
    assert_eq!(place.location_uuid, Some(location));
    assert_eq!(place.root_path.as_deref(), Some(root.as_str()));
    assert_eq!(place.project_id, project);
    assert_eq!(
        fx.handle
            .session_place(SessionRef::Uuid(session))
            .await?
            .as_ref(),
        Some(place)
    );
    Ok(())
}

#[tokio::test]
async fn session_places_unlocated_session_has_machine_and_project() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = fx.unresolved("/srv/places-unlocated").await?;
    let place = fx
        .handle
        .session_place(SessionRef::Uuid(session))
        .await?
        .ok_or_else(|| anyhow::anyhow!("no place"))?;
    assert_eq!(place.machine_uuid, Some(fx.machine));
    assert_eq!(place.location_uuid, None);
    assert_eq!(place.root_path, None);
    assert_eq!(place.project_id, fx.sentinel);
    Ok(())
}

#[tokio::test]
async fn admit_existing_located_row_returns_root_path() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("admit-root").await?;
    let root = fx.root("admit-root/repo");
    let location = fx.location(project, &root).await?;
    let session = fx.located(&root, project, location, "location").await?;
    let mut conn = fx.handle.pool().acquire().await?;
    let admitted = admit(&mut conn, &sighting(&fx, session, SightedVia::Capture)).await?;
    assert!(!admitted.created);
    assert_eq!(admitted.location_uuid, Some(location));
    assert_eq!(admitted.root_path.as_deref(), Some(root.as_str()));
    assert_eq!(admitted.project_id, project);
    Ok(())
}
