use chrono::{TimeDelta, Utc};
use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

async fn isolated() -> anyhow::Result<(TestDbHandle, PersistHandle)> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire_isolated().await?;
    let persist = PersistHandle::connect(&db.database_url).await?;
    Ok((db, persist))
}

async fn machine_with_boot(persist: &PersistHandle) -> anyhow::Result<Uuid> {
    let machine = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO projects.machines (machine_uuid, name, host_name) VALUES ($1, $2, $2)",
    )
    .bind(machine)
    .bind(format!("m-{}", machine.simple()))
    .execute(&persist.pool)
    .await?;
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at)
         VALUES ($1, $2, 'shared', now())",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .execute(&persist.pool)
    .await?;
    Ok(machine)
}

async fn observed(
    persist: &PersistHandle,
    machine: Uuid,
    scope: &str,
    credit: Credit,
    minutes_ago: i64,
) -> anyhow::Result<()> {
    let at = Utc::now() - TimeDelta::minutes(minutes_ago);
    let row = DependencyRow {
        dependency: DEPENDENCY.to_owned(),
        scope: scope.to_owned(),
        condition: credit.as_str().to_owned(),
        since: at,
        detail: json!({}),
        affects_sessions: true,
        checked_at: at,
    };
    persist.upsert_dependency(machine, &row).await?;
    Ok(())
}

#[tokio::test]
async fn credit_scope_shared_and_distinct() -> anyhow::Result<()> {
    let (_db, persist) = isolated().await?;
    let a = machine_with_boot(&persist).await?;
    let b = machine_with_boot(&persist).await?;
    observed(&persist, a, "shared0000000000", Credit::OutOfCredit, 3).await?;
    observed(&persist, a, "distinct00000000", Credit::OutOfCredit, 3).await?;
    let state = super::super::cache::read(&persist, Some(b)).await?;
    assert_eq!(
        effective(newest(&state, "shared0000000000"), Utc::now()),
        Some(Credit::OutOfCredit)
    );
    assert_eq!(
        effective(newest(&state, "other00000000000"), Utc::now()),
        None
    );
    observed(&persist, b, "shared0000000000", Credit::Answering, 1).await?;
    let state = super::super::cache::read(&persist, Some(a)).await?;
    assert_eq!(
        effective(newest(&state, "shared0000000000"), Utc::now()),
        Some(Credit::Answering)
    );
    assert_eq!(
        effective(newest(&state, "distinct00000000"), Utc::now()),
        Some(Credit::OutOfCredit)
    );
    Ok(())
}
