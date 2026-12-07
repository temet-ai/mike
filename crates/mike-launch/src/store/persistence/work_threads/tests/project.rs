use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use uuid::Uuid;

use super::super::WorkThreadError;
use super::fixture;

async fn add_location(
    handle: &PersistHandle,
    machine: Uuid,
    root: &str,
    project: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO projects.locations(project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now())",
    )
    .bind(project)
    .bind(machine)
    .bind(root)
    .execute(handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn a_location_on_this_machine_outranks_a_bare_project_path_and_a_shared_name_is_ambiguous()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let host = Uuid::new_v4();
    f.handle.ensure_machine(host, "host").await?;
    f.handle.set_host_machine(host);
    let duplicate = f
        .handle
        .define_knowledge_project("duplicate", Uuid::new_v4())
        .await?;
    sqlx::query("UPDATE projects.projects SET project_path = '/shared/checkout' WHERE id = $1")
        .bind(duplicate.id)
        .execute(f.handle.pool())
        .await?;
    let canonical = f
        .handle
        .define_knowledge_project("canonical", Uuid::new_v4())
        .await?;
    add_location(&f.handle, host, "/shared/checkout", canonical.id).await?;

    let by_location = f
        .handle
        .launch()
        .resolve_work_thread_project("/shared/checkout")
        .await?;
    assert_eq!(by_location.map(|p| p.id), Some(canonical.id));

    let rival = f
        .handle
        .define_knowledge_project("canonical", Uuid::new_v4())
        .await?;
    let ambiguous = f
        .handle
        .launch()
        .resolve_work_thread_project("canonical")
        .await;
    assert!(
        matches!(&ambiguous, Err(WorkThreadError::Invalid(m)) if m.contains("project UUID")),
        "{ambiguous:?}"
    );
    for merged in [rival.id, duplicate.id] {
        sqlx::query("UPDATE projects.projects SET merged_into_id = $2 WHERE id = $1")
            .bind(merged)
            .bind(canonical.id)
            .execute(f.handle.pool())
            .await?;
    }
    let by_name = f
        .handle
        .launch()
        .resolve_work_thread_project("canonical")
        .await?;
    assert_eq!(by_name.map(|p| p.id), Some(canonical.id));
    let by_uuid = f
        .handle
        .launch()
        .resolve_work_thread_project(&duplicate.project_uuid.to_string())
        .await?;
    assert_eq!(by_uuid.map(|p| p.id), Some(canonical.id));
    assert!(
        f.handle
            .launch()
            .resolve_work_thread_project("/nowhere")
            .await?
            .is_none()
    );
    Ok(())
}
