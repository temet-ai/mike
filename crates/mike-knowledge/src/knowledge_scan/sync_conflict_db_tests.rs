use super::files::{Scope, SourceKind};
use super::sync::{ScanMemo, Spec, SyncError, sync_source};
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::project_knowledge::{MachineSourceInput, SourceOwner};
use crate::store::persistence::{PersistHandle, test_support::TestDb};
use std::path::PathBuf;
use uuid::Uuid;

async fn conflict(handle: &PersistHandle, owner: SourceOwner) -> anyhow::Result<String> {
    let spec = Spec {
        name: "skills".into(),
        kind: SourceKind::Skills,
        root: PathBuf::from("/home/x/.claude/skills"),
        scope: Scope::default(),
        declared: false,
    };
    let outcome = sync_source(
        handle,
        owner,
        &spec,
        None,
        &mut ScanMemo::default(),
        &mut Vec::new(),
    )
    .await;
    match outcome {
        Err(error @ SyncError::RootConflict { .. }) => Ok(error.to_string()),
        other => anyhow::bail!("expected a root conflict, got {other:?}"),
    }
}

#[tokio::test]
async fn a_root_conflict_names_the_owner_and_the_root_already_stored() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = PersistHandle::connect(&db.database_url).await?;
    let machine = Uuid::new_v4();
    sqlx::query("INSERT INTO projects.machines (machine_uuid, name) VALUES ($1, $2)")
        .bind(machine)
        .bind(format!("machine-{machine}"))
        .execute(handle.pool())
        .await?;
    handle
        .knowledge()
        .register_machine_knowledge_sources(&[MachineSourceInput {
            machine_uuid: machine,
            name: "skills".into(),
            root_path: "/root/.claude/skills".into(),
        }])
        .await?;

    assert_eq!(
        conflict(&handle, SourceOwner::Machine(machine)).await?,
        format!(
            "the source name already refers to a different root: machine {machine} stores it at /root/.claude/skills"
        )
    );
    assert_eq!(
        conflict(&handle, SourceOwner::Location(machine)).await?,
        format!(
            "the source name already refers to a different root: location {machine} has no stored row that could be read"
        )
    );
    Ok(())
}
