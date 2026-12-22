use super::{RERANKS, Rig};
use crate::machine_state::{Capability, CapabilityRow};

#[tokio::test]
async fn scoped_executor_waits_for_capability_then_admits_without_a_lease() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let machine = rig.machine("cold-executor").await?;
    let role = &RERANKS;
    assert!(!machine.may_execute_worker(role).await);
    machine
        .record_capabilities(&[CapabilityRow::new(
            Capability::RerankerEndpoint,
            true,
            Some("hydrated".to_owned()),
        )])
        .await?;
    assert!(machine.may_execute_worker(role).await);
    assert_eq!(rig.holder(role.name).await?, None);
    rig.cleanup().await
}

#[tokio::test]
async fn scoped_executor_capability_read_failure_retries_after_hydration() -> anyhow::Result<()> {
    let Some(rig) = Rig::boot().await? else {
        return Ok(());
    };
    let machine = rig.machine("unavailable-executor").await?;
    let role = &RERANKS;
    sqlx::query("ALTER TABLE projects.machine_capabilities RENAME TO unavailable_capabilities")
        .execute(rig.base.pool())
        .await?;
    assert!(!machine.may_execute_worker(role).await);
    sqlx::query("ALTER TABLE projects.unavailable_capabilities RENAME TO machine_capabilities")
        .execute(rig.base.pool())
        .await?;
    machine
        .record_capabilities(&[CapabilityRow::new(
            Capability::RerankerEndpoint,
            true,
            Some("read recovered".to_owned()),
        )])
        .await?;
    assert!(machine.may_execute_worker(role).await);
    assert_eq!(rig.holder(role.name).await?, None);
    rig.cleanup().await
}
