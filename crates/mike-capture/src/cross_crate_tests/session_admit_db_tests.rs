use uuid::Uuid;

use crate::store::models::RequestId;
use crate::store::persistence::capture_repo::CapturePersist as _;
use crate::store::persistence::request_write::IdMode;
use crate::store::persistence::session_tree::tree_fixture::{Fixture, registration, row};
use crate::store::persistence::{PersistError, PersistHandle};

#[tokio::test]
async fn capture_sighting_new_row_has_machine() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = Uuid::new_v4();
    let req = crate::store::tests::make_test_request(
        Some(RequestId::from_raw(63_001)),
        &session.to_string(),
    );
    fx.handle
        .capture_rows()
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await?;
    let found = row(&fx, session).await?;
    assert_eq!(found.and_then(|r| r.machine_uuid), Some(fx.machine));
    Ok(())
}

#[tokio::test]
async fn admit_without_joined_machine_is_refused_and_inserts_nothing() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let unjoined = PersistHandle::connect(&fx.db.database_url).await?;
    let session = Uuid::new_v4();
    let req = crate::store::tests::make_test_request(
        Some(RequestId::from_raw(63_002)),
        &session.to_string(),
    );
    let refused = unjoined
        .capture_rows()
        .insert_request_initial(&req, true, IdMode::Ensure)
        .await;
    assert!(matches!(refused, Err(PersistError::HostMachineNotJoined(s)) if s == session));
    let registered = unjoined
        .register_workspace_session(registration(session, "/srv/unjoined"))
        .await;
    assert!(matches!(
        registered,
        Err(PersistError::HostMachineNotJoined(_))
    ));
    assert!(unjoined.ensure_runtime_session(session).await.is_err());
    assert_eq!(row(&fx, session).await?, None);
    Ok(())
}

#[tokio::test]
async fn snapshot_after_replacement_writes_under_persisted_project() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let first = fx.project("snap-first").await?;
    let second = fx.project("snap-second").await?;
    let from = fx.location(first, &fx.root("snap/first")).await?;
    let to = fx.location(second, &fx.root("snap/second")).await?;
    let session = fx
        .located(&fx.root("snap/first"), first, from, "location")
        .await?;
    let id = row(&fx, session).await?.map(|r| r.id).unwrap_or_default();
    let mut tx = fx.handle.pool().begin().await?;
    crate::store::persistence::project_state::place::move_session(
        &mut tx,
        id,
        Some(from),
        Some(to),
    )
    .await?;
    tx.commit().await?;
    let mut req = crate::store::tests::make_test_request(
        Some(RequestId::from_raw(63_003)),
        &session.to_string(),
    );
    fx.handle
        .capture_rows()
        .insert_request_initial(&req, false, IdMode::Ensure)
        .await?;
    req.status = crate::store::models::RequestStatus::Complete;
    req.completed_at = Some(req.created_at);
    fx.handle.capture_rows().snapshot_request(&req).await?;
    assert_eq!(fx.request_projects(session).await?, vec![second]);
    Ok(())
}
