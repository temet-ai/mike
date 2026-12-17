use std::time::Instant;

use uuid::Uuid;

use super::knowledge::{SweepCtx, SweepUpkeep, WORKER, sweep_if_leader, sweep_logging_errors};
use super::knowledge_key::LEASE_ROLE;
use super::knowledge_key_tests::disabled;
use super::knowledge_tests::{breaker, embedding_server};
use crate::analysis::EmbeddingService;
use crate::machine_state::{Capability, CapabilityRow, join::join_as};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use crate::worker_state::Refusal;

#[tokio::test]
async fn a_machine_whose_embedder_fails_leaves_the_lease_to_one_that_works() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let (_server, service) = embedding_server().await;
    let failing = db.persist().await?.as_machine(Uuid::new_v4());
    let working = db.persist().await?.as_machine(Uuid::new_v4());
    let mut open = breaker();
    for _ in 0..3 {
        open.record(false, Instant::now());
    }
    assert!(!sweep_if_leader(&failing, &service, &mut open).await?);
    assert!(sweep_if_leader(&working, &service, &mut breaker()).await?);
    assert!(
        !failing
            .holds_worker_role(LEASE_ROLE, std::time::Duration::from_secs(30))
            .await
    );
    db.cleanup().await
}

async fn refusal_of_one_sweep(
    persist: &PersistHandle,
    service: &EmbeddingService,
) -> anyhow::Result<Refusal> {
    let record = crate::worker_state::record(Some(persist), WORKER).await;
    let sweep = SweepCtx {
        persist,
        service,
        record: &record,
    };
    let lease = std::time::Duration::from_secs(30);
    sweep_logging_errors(&sweep, &mut breaker(), &mut SweepUpkeep::default(), lease).await;
    let machine = persist.host_machine().unwrap_or_default();
    persist.upsert_worker_rows(machine, &[record.row()]).await?;
    persist
        .load_worker_row(machine, WORKER.name)
        .await?
        .and_then(|row| row.last_refusal())
        .ok_or_else(|| anyhow::anyhow!("the sweep recorded no refusal"))
}

#[tokio::test]
async fn embedding_sweep_without_a_server_reads_cannot_serve() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let (_server, working) = embedding_server().await;
    let off = disabled(&working);
    let said = off
        .unavailable_reason()
        .ok_or_else(|| anyhow::anyhow!("a disabled service is available"))?;
    let without_server = Refusal::cannot_serve(said);
    let machine = Uuid::new_v4();
    let persist = db.persist().await?.as_machine(machine);
    join_as(&persist, machine, "no-embedder", &[LEASE_ROLE.name]).await?;
    assert_eq!(refusal_of_one_sweep(&persist, &off).await?, without_server);

    persist
        .record_capabilities(&[CapabilityRow::new(
            Capability::EmbedderEndpoint,
            false,
            Some("connection refused".to_owned()),
        )])
        .await?;
    let refused = refusal_of_one_sweep(&persist, &working).await?;
    assert_eq!(refused.skip, crate::worker_state::Skip::CannotServe);
    assert_ne!(refused, without_server);
    assert!(
        refused
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("connection refused")),
        "{refused:?}"
    );
    assert_eq!(refusal_of_one_sweep(&persist, &off).await?, without_server);
    db.cleanup().await
}
