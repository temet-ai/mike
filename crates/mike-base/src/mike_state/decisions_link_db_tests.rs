use std::time::Instant;

use chrono::Utc;
use uuid::Uuid;

use super::alerts::{Alerts, evaluate};
use super::local::Local;
use crate::llm::decisions::breaker::{OPEN_AFTER, SHARED};
use crate::llm::link_state::{self, DECISIONS};
use crate::machine_state::{Capability, CapabilityRow};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, seed_machine};

const OUR_MODEL: &str = "mike's own decision model does not answer";

async fn alerts_on(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<Alerts> {
    let state = super::cache::read(persist, Some(machine)).await?;
    Ok(evaluate(&state, &Local::default(), Utc::now()))
}

fn link_notices(alerts: &Alerts) -> Vec<(&str, &str)> {
    alerts
        .notices
        .iter()
        .filter(|fact| fact.id == "link")
        .map(|fact| (fact.detail.as_str(), fact.fix.as_str()))
        .collect()
}

#[tokio::test]
async fn the_decisions_link_ignores_openrouter_and_names_our_model_when_it_stops()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let base = db.persist().await?;
    let machine = seed_machine(base.pool(), Uuid::new_v4()).await?;
    let persist = base.as_machine(machine);
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at)
         VALUES ($1, gen_random_uuid(), 'shared', now())",
    )
    .bind(machine)
    .execute(persist.pool())
    .await?;
    persist
        .record_capabilities(&[CapabilityRow::new(
            Capability::OpenRouterKey,
            false,
            Some("no key and no credit".to_owned()),
        )])
        .await?;

    let without_openrouter = alerts_on(&persist, machine).await?;
    let named: Vec<&str> = link_notices(&without_openrouter)
        .into_iter()
        .map(|(detail, _)| detail)
        .collect();
    assert_eq!(named, ["LLM link provider:openrouter is no key"]);

    for _ in 0..OPEN_AFTER {
        let _ = SHARED.failed(Instant::now());
    }
    let row = link_state::get(DECISIONS).ok_or_else(|| anyhow::anyhow!("no link row"))?;
    sqlx::query(
        "INSERT INTO state.llm_links (machine_uuid, link, failures, failing_since, open_until)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(machine)
    .bind(DECISIONS)
    .bind(row.failures)
    .bind(row.failing_since)
    .bind(row.open_until)
    .execute(persist.pool())
    .await?;
    let stopped = alerts_on(&persist, machine).await?;
    let ours = link_notices(&stopped)
        .into_iter()
        .find(|(detail, _)| *detail == OUR_MODEL);
    let (_, fix) = ours.ok_or_else(|| anyhow::anyhow!("{:?}", stopped.notices))?;
    assert!(fix.contains("local_answers.url"), "{fix}");
    assert!(!fix.to_lowercase().contains("openrouter"), "{fix}");
    sqlx::query("UPDATE state.llm_links SET open_until = now() - interval '1 hour'")
        .execute(persist.pool())
        .await?;
    let between_probes = alerts_on(&persist, machine).await?;
    assert!(
        link_notices(&between_probes)
            .iter()
            .any(|(detail, _)| *detail == OUR_MODEL),
        "the notice stays until the model answers"
    );
    SHARED.succeeded();
    persist.pool().close().await;
    db.cleanup().await
}
