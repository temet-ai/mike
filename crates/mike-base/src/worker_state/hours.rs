use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};
use std::time::Duration;

use chrono::{DateTime, DurationRound, TimeDelta, Utc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::record::{Inner, WorkerRecord};
use crate::store::persistence::PersistHandle;

pub const FLUSH_EVERY: Duration = Duration::from_secs(60);
pub const KEEP_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub runs: i32,
    pub empty_runs: i32,
    pub skips: i32,
    pub failures: i32,
}

#[derive(Debug, Default)]
pub struct HourCounts {
    hours: BTreeMap<DateTime<Utc>, Counts>,
}

impl HourCounts {
    pub fn entry(&mut self, hour: DateTime<Utc>) -> &mut Counts {
        self.hours.entry(hour).or_default()
    }

    fn take(&mut self) -> BTreeMap<DateTime<Utc>, Counts> {
        std::mem::take(&mut self.hours)
    }

    fn restore(&mut self, taken: BTreeMap<DateTime<Utc>, Counts>) {
        for (hour, counts) in taken {
            let held = self.entry(hour);
            held.runs += counts.runs;
            held.empty_runs += counts.empty_runs;
            held.skips += counts.skips;
            held.failures += counts.failures;
        }
    }
}

pub fn hour_of(at: DateTime<Utc>) -> DateTime<Utc> {
    at.duration_trunc(TimeDelta::hours(1)).unwrap_or(at)
}

static RECORDS: LazyLock<Mutex<Vec<Weak<Inner>>>> = LazyLock::new(Mutex::default);

pub(super) fn register(record: &WorkerRecord) {
    let mut records = RECORDS.lock().unwrap_or_else(PoisonError::into_inner);
    records.retain(|weak| weak.strong_count() > 0);
    records.push(Arc::downgrade(&record.inner));
}

pub fn live_records() -> Vec<WorkerRecord> {
    RECORDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(Weak::upgrade)
        .map(|inner| WorkerRecord { inner })
        .collect()
}

type HourRow = (String, DateTime<Utc>, i32, i32, i32, i32);

fn drain(records: &[WorkerRecord]) -> Vec<(WorkerRecord, BTreeMap<DateTime<Utc>, Counts>)> {
    records
        .iter()
        .filter(|record| record.inner.sink.is_some())
        .map(|record| (record.clone(), record.held().hours.take()))
        .filter(|(_, taken)| !taken.is_empty())
        .collect()
}

fn rows_of(drained: &[(WorkerRecord, BTreeMap<DateTime<Utc>, Counts>)]) -> Vec<HourRow> {
    drained
        .iter()
        .flat_map(|(record, taken)| {
            taken.iter().map(|(hour, counts)| {
                (
                    record.name().to_owned(),
                    *hour,
                    counts.runs,
                    counts.empty_runs,
                    counts.skips,
                    counts.failures,
                )
            })
        })
        .collect()
}

pub async fn flush_once(persist: &PersistHandle, machine: Uuid) {
    let drained = drain(&live_records());
    if drained.is_empty() {
        return;
    }
    let rows = rows_of(&drained);
    if let Err(error) = persist.add_worker_hours(machine, &rows).await {
        tracing::warn!(%error, "worker hour counts not saved yet; kept for the next flush");
        for (record, taken) in drained {
            record.held().hours.restore(taken);
        }
    }
}

pub async fn run_flusher(persist: PersistHandle, machine: Uuid, shutdown: CancellationToken) {
    let mut pruned_hour = None;
    while next_flush(&shutdown).await {
        flush_once(&persist, machine).await;
        prune_once_an_hour(&persist, machine, &mut pruned_hour).await;
    }
    flush_once(&persist, machine).await;
}

async fn next_flush(shutdown: &CancellationToken) -> bool {
    tokio::select! {
        biased;
        () = shutdown.cancelled() => false,
        () = tokio::time::sleep(FLUSH_EVERY) => true,
    }
}

async fn prune_once_an_hour(
    persist: &PersistHandle,
    machine: Uuid,
    pruned_hour: &mut Option<DateTime<Utc>>,
) {
    let hour = hour_of(Utc::now());
    if *pruned_hour == Some(hour) {
        return;
    }
    *pruned_hour = Some(hour);
    let horizon = Utc::now() - TimeDelta::days(KEEP_DAYS);
    if let Err(error) = persist.prune_worker_history(machine, horizon).await {
        tracing::warn!(%error, "old worker hours not pruned this hour");
    }
}

pub fn find(name: &str) -> Option<WorkerRecord> {
    live_records()
        .into_iter()
        .find(|record| record.name() == name)
}

pub async fn find_or_open(
    persist: Option<&PersistHandle>,
    spec: super::WorkerSpec,
) -> WorkerRecord {
    match find(spec.name) {
        Some(record) => record,
        None => super::record(persist, spec).await,
    }
}
