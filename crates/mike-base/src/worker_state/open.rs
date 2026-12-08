use std::time::Duration;

use super::record::{Sink, WorkerRecord, blank_row};
use super::spec::{Skip, WorkerSpec};
use crate::mike_state::wait_for_boot;
use crate::state_store::queue;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::workers::WorkerRow;

pub const LOAD_DEADLINE: Duration = Duration::from_secs(2);
pub const DECLINE_WAITS_FOR_BOOT: Duration = Duration::from_secs(120);

pub type SeedFuture<'a> = futures::future::BoxFuture<
    'a,
    Result<Option<chrono::DateTime<chrono::Utc>>, crate::store::persistence::PersistError>,
>;

pub async fn record(persist: Option<&PersistHandle>, spec: WorkerSpec) -> WorkerRecord {
    record_seeded(persist, spec, None).await
}

pub async fn record_seeded(
    persist: Option<&PersistHandle>,
    spec: WorkerSpec,
    seed: Option<SeedFuture<'_>>,
) -> WorkerRecord {
    let Some((persist, machine)) = persist.and_then(|p| p.host_machine().map(|m| (p, m))) else {
        return WorkerRecord::detached(spec);
    };
    let sink = Sink {
        persist: persist.clone(),
        machine,
    };
    let seed = seed.or_else(|| spec.seed.map(|seed| seed(persist)));
    let (row, seeded) = load_or_seed(&sink, &spec, seed).await;
    WorkerRecord::from_parts(spec, Some(sink), queue().clone(), row, seeded)
}

async fn load_or_seed(
    sink: &Sink,
    spec: &WorkerSpec,
    seed: Option<SeedFuture<'_>>,
) -> (WorkerRow, bool) {
    let loaded = tokio::time::timeout(
        LOAD_DEADLINE,
        sink.persist.load_worker_row(sink.machine, spec.name),
    )
    .await;
    match loaded {
        Ok(Ok(Some(stored))) => (with_spec(stored, spec), false),
        Ok(Ok(None)) => seed_row(sink, spec, seed).await,
        Ok(Err(error)) => not_loaded(spec, &error.to_string()),
        Err(_) => not_loaded(spec, "timed out"),
    }
}

fn with_spec(stored: WorkerRow, spec: &WorkerSpec) -> WorkerRow {
    let fresh = blank_row(spec);
    WorkerRow {
        role: fresh.role,
        cadence_kind: fresh.cadence_kind,
        cadence_secs: fresh.cadence_secs,
        record_interval_secs: fresh.record_interval_secs,
        lease_timeout_secs: fresh.lease_timeout_secs,
        ..stored
    }
}

async fn seed_row(
    sink: &Sink,
    spec: &WorkerSpec,
    seed: Option<SeedFuture<'_>>,
) -> (WorkerRow, bool) {
    let mut row = blank_row(spec);
    let Some(seed) = seed else {
        return (row, false);
    };
    let found = tokio::time::timeout(LOAD_DEADLINE, seed).await;
    let Ok(Ok(Some(at))) = found else {
        return (row, false);
    };
    row.last_finished_at = Some(at);
    row.boot_id = crate::mike_state::current_boot();
    if let Err(error) = sink
        .persist
        .upsert_worker_rows(sink.machine, std::slice::from_ref(&row))
        .await
    {
        tracing::warn!(worker = spec.name, %error, "seeded worker record not saved; it is seeded again next boot");
    }
    (row, true)
}

pub fn declined(persist: Option<&PersistHandle>, spec: WorkerSpec, skip: Skip) {
    let Some((persist, machine)) = persist.and_then(|p| p.host_machine().map(|m| (p.clone(), m)))
    else {
        return;
    };
    tracing::info!(
        worker = spec.name,
        reason = skip.as_str(),
        "worker not started"
    );
    tokio::spawn(async move {
        let Some(boot_id) = wait_for_boot(DECLINE_WAITS_FOR_BOOT).await else {
            return;
        };
        let mut row = blank_row(&spec);
        row.boot_id = Some(boot_id);
        row.last_outcome = Some("declined".to_owned());
        row.last_skip = Some(skip.as_str().to_owned());
        if let Err(error) = persist.upsert_worker_rows(machine, &[row]).await {
            tracing::warn!(worker = spec.name, %error, "declined worker record not saved");
        }
    });
}

fn not_loaded(spec: &WorkerSpec, reason: &str) -> (WorkerRow, bool) {
    tracing::warn!(
        worker = spec.name,
        reason,
        "worker record not loaded; it starts from nothing this boot"
    );
    (blank_row(spec), false)
}
