use uuid::Uuid;

use super::join::{join, join_as};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::pool_classes::PoolClass;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

async fn isolated() -> anyhow::Result<Option<(TestDbHandle, PersistHandle)>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = factory.acquire_isolated().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    Ok(Some((db, persist)))
}

async fn machine_row(
    persist: &PersistHandle,
    machine: Uuid,
) -> anyhow::Result<Option<(String, String, Option<String>)>> {
    Ok(sqlx::query_as(
        "SELECT name, name_source, host_name FROM projects.machines WHERE machine_uuid = $1",
    )
    .bind(machine)
    .fetch_optional(persist.pool())
    .await?)
}

async fn provider_rows(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT capability FROM projects.machine_capabilities
          WHERE machine_uuid = $1 AND capability LIKE 'provider:%' AND ok
          ORDER BY capability",
    )
    .bind(machine)
    .fetch_all(persist.pool())
    .await?)
}

#[tokio::test]
async fn join_writes_row_and_providers_and_sets_host_machine() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = Uuid::new_v4();
    join(&persist, machine, &[]).await?;
    let Some((name, source, host)) = machine_row(&persist, machine).await? else {
        anyhow::bail!("join wrote no machine row");
    };
    assert_eq!(source, "host");
    assert_eq!(host.as_deref(), Some(name.as_str()));
    assert_eq!(
        provider_rows(&persist, machine).await?,
        vec![
            "provider:agy",
            "provider:claude",
            "provider:codex",
            "provider:local",
            "provider:openrouter"
        ]
    );
    persist.rename_machine(machine, "Operator Box").await?;
    join_as(&persist, machine, "a-new-hostname", &[]).await?;
    let Some((renamed, renamed_source, kept_host)) = machine_row(&persist, machine).await? else {
        anyhow::bail!("the machine row went missing on the second join");
    };
    assert_eq!(renamed, "Operator Box");
    assert_eq!(renamed_source, "operator");
    assert_eq!(kept_host, host);
    assert_eq!(
        persist.on(PoolClass::Background).host_machine(),
        Some(machine)
    );
    db.cleanup().await
}

#[tokio::test]
async fn join_name_taken_by_another_machine_gets_uuid_suffix() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    join_as(&persist, first, "twin", &[]).await?;
    join_as(&persist, second, "twin", &[]).await?;
    let Some((name, _, host)) = machine_row(&persist, second).await? else {
        anyhow::bail!("the second machine has no row");
    };
    assert_eq!(name, super::join::fallback_name("twin", second));
    assert_eq!(host.as_deref(), Some("twin"));
    db.cleanup().await
}

#[tokio::test]
async fn unknown_own_lease_rows_are_deleted_at_join() -> anyhow::Result<()> {
    let Some((db, persist)) = isolated().await? else {
        return Ok(());
    };
    let machine = Uuid::new_v4();
    let other = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO llm.worker_leases(role, machine_uuid, heartbeat_at)
         VALUES ('known_role', $1, now()), ('gone_role_mine', $1, now()),
                ('gone_role_other', $2, now())",
    )
    .bind(machine)
    .bind(other)
    .execute(persist.pool())
    .await?;
    join(&persist, machine, &["known_role"]).await?;
    let left: Vec<(String, Uuid)> =
        sqlx::query_as("SELECT role, machine_uuid FROM llm.worker_leases ORDER BY role")
            .fetch_all(persist.pool())
            .await?;
    assert_eq!(
        left,
        vec![
            ("gone_role_other".to_owned(), other),
            ("known_role".to_owned(), machine)
        ]
    );
    db.cleanup().await
}
