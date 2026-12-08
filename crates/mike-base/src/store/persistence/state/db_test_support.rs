use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

pub(super) async fn isolated() -> anyhow::Result<(TestDbHandle, PersistHandle)> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire_isolated().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    Ok((db, persist))
}

pub(super) async fn shared() -> anyhow::Result<(TestDbHandle, PersistHandle)> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    Ok((db, persist))
}

pub(super) async fn machine(persist: &PersistHandle) -> anyhow::Result<Uuid> {
    let machine = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO projects.machines (machine_uuid, name, host_name) VALUES ($1, $2, $2)",
    )
    .bind(machine)
    .bind(format!("m-{}", machine.simple()))
    .execute(persist.pool())
    .await?;
    Ok(machine)
}

pub(super) struct Boot<'a> {
    pub machine: Uuid,
    pub started_secs_ago: f64,
    pub beaten_secs_ago: Option<f64>,
    pub known_roles: Option<&'a [&'a str]>,
    pub migration_version: Option<i64>,
}

pub(super) async fn boot(persist: &PersistHandle, boot: &Boot<'_>) -> anyhow::Result<i64> {
    let known: Option<Vec<String>> = boot
        .known_roles
        .map(|roles| roles.iter().map(|r| (*r).to_owned()).collect());
    Ok(sqlx::query_scalar(
        "INSERT INTO state.boots
             (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at, known_roles,
              migration_version)
         VALUES ($1, $2, 'shared', now() - make_interval(secs => $3),
                 now() - make_interval(secs => $4), $5, $6)
         RETURNING id",
    )
    .bind(boot.machine)
    .bind(Uuid::new_v4())
    .bind(boot.started_secs_ago)
    .bind(boot.beaten_secs_ago)
    .bind(known)
    .bind(boot.migration_version)
    .fetch_one(persist.pool())
    .await?)
}

pub(super) async fn lease(
    persist: &PersistHandle,
    role: &str,
    machine: Uuid,
    age_secs: f64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.worker_leases (role, machine_uuid, heartbeat_at)
         VALUES ($1, $2, now() - make_interval(secs => $3))
         ON CONFLICT (role) DO UPDATE
            SET machine_uuid = EXCLUDED.machine_uuid, heartbeat_at = EXCLUDED.heartbeat_at",
    )
    .bind(role)
    .bind(machine)
    .bind(age_secs)
    .execute(persist.pool())
    .await?;
    Ok(())
}
