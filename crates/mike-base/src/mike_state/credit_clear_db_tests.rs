use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

const SCOPE: &str = "clear00000000000";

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

async fn out_of_credit_on(
    persist: &PersistHandle,
    machine: Uuid,
    at: DateTime<Utc>,
) -> anyhow::Result<()> {
    let row = DependencyRow {
        dependency: DEPENDENCY.to_owned(),
        scope: SCOPE.to_owned(),
        condition: Credit::OutOfCredit.as_str().to_owned(),
        since: at,
        detail: json!({}),
        affects_sessions: true,
        checked_at: at,
    };
    persist.upsert_dependency(machine, &row).await?;
    Ok(())
}

async fn answered_by(
    persist: &PersistHandle,
    machine: Uuid,
    since: DateTime<Utc>,
) -> anyhow::Result<bool> {
    for _ in 0..100 {
        let found: Option<bool> = sqlx::query_scalar(
            "SELECT true FROM state.dependencies
              WHERE machine_uuid = $1 AND dependency = $2 AND scope = $3
                AND condition = 'answering' AND checked_at >= $4",
        )
        .bind(machine)
        .bind(DEPENDENCY)
        .bind(SCOPE)
        .bind(since)
        .fetch_optional(&persist.pool)
        .await?;
        if found.is_some() {
            return Ok(true);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(false)
}

#[tokio::test]
async fn answering_after_another_machines_402_clears_it_for_both() -> anyhow::Result<()> {
    let (_db, persist) = isolated().await?;
    let a = machine_with_boot(&persist).await?;
    let b = machine_with_boot(&persist).await?;
    persist.set_host_machine(b);
    install_sink(&persist);
    forget_for_tests();

    let before = Utc::now() - TimeDelta::minutes(5);
    observe_at(SCOPE, Credit::Answering, before);
    assert!(answered_by(&persist, b, before).await?);

    out_of_credit_on(&persist, a, Utc::now() - TimeDelta::minutes(3)).await?;
    cache().offer(super::super::cache::read(&persist, Some(b)).await?);
    assert!(!admits(SCOPE), "machine b sees machine a's newer 402");

    let after = crate::worker_state::record::now_micros();
    observe_at(SCOPE, Credit::Answering, after);
    assert!(
        answered_by(&persist, b, after).await?,
        "machine b's success after the 402 is written"
    );

    let seen_by_a = super::super::cache::read(&persist, Some(a)).await?;
    assert_eq!(
        effective(shared(&seen_by_a, SCOPE), Utc::now()),
        Some(Credit::Answering)
    );
    cache().offer(super::super::cache::read(&persist, Some(b)).await?);
    assert!(admits(SCOPE), "machine b admits");

    forget_for_tests();
    cache().offer(seen_by_a.clone());
    assert!(admits(SCOPE), "machine a admits, with only the shared rows");
    let health_a =
        super::super::alerts::evaluate(&seen_by_a, &super::super::Local::default(), Utc::now());
    assert!(
        !health_a.alerts.iter().any(|fact| fact.id == "llm_credit"),
        "machine a's health shows no credit alert"
    );
    Ok(())
}
