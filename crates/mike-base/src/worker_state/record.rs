use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::time::Instant;
use uuid::Uuid;

use super::hours::HourCounts;
use super::result::RunResult;
use super::spec::{Cadence, DueReason, Trigger, WorkerSpec, due_every};
use crate::mike_state::current_boot;
use crate::mike_state::failing::PassKind;
use crate::state_store::{RowKey, RowValue, WriteQueue, queue};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::workers::{WorkerFinish, WorkerRow};

pub const WRITE_AT_MOST_EVERY: Duration = Duration::from_secs(60);
pub const FINISH_DEADLINE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ran {
    pub empty: bool,
    pub due: DueReason,
    pub window_start: Option<DateTime<Utc>>,
    pub trigger: Trigger,
}

impl Ran {
    pub fn event(empty: bool) -> Self {
        Self {
            empty,
            due: DueReason::InputChanged,
            trigger: Trigger::Event,
            window_start: None,
        }
    }

    pub fn scheduled(empty: bool, due: DueReason) -> Self {
        Self {
            empty,
            due,
            window_start: None,
            trigger: Trigger::Schedule,
        }
    }
}

#[derive(Clone)]
pub(super) struct Sink {
    pub persist: PersistHandle,
    pub machine: Uuid,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shown {
    pub outcome: Option<String>,
    pub skip: Option<String>,
    pub reason: Option<String>,
    pub failing: Vec<PassKind>,
}

impl Shown {
    fn of(row: &WorkerRow) -> Self {
        let reason = row.last_result.as_ref().and_then(|r| r["reason"].as_str());
        Self {
            outcome: row.last_outcome.clone(),
            skip: row.last_skip.clone(),
            reason: reason.map(str::to_owned),
            failing: row.failing.kinds().map(|(kind, _)| kind).collect(),
        }
    }
}

pub(super) struct Held {
    pub row: WorkerRow,
    pub last_write: Option<Instant>,
    pub written: Option<Shown>,
    pub before_finished: Option<DateTime<Utc>>,
    pub before_window: Option<DateTime<Utc>>,
    pub seeded: bool,
    pub pending_finish: Option<WorkerFinish>,
    pub hours: HourCounts,
    pub run_started: Option<DateTime<Utc>>,
    pub run_generation: u64,
    pub run_wake: Option<tokio::task::AbortHandle>,
}

pub(super) struct Inner {
    pub spec: WorkerSpec,
    pub sink: Option<Sink>,
    pub writes: bool,
    pub queue: Arc<WriteQueue>,
    pub held: Mutex<Held>,
}

#[derive(Clone)]
pub struct WorkerRecord {
    pub(super) inner: Arc<Inner>,
}

impl std::fmt::Debug for WorkerRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkerRecord")
            .field("worker", &self.inner.spec.name)
            .finish()
    }
}

pub fn blank_row(spec: &WorkerSpec) -> WorkerRow {
    WorkerRow {
        worker: spec.name.to_owned(),
        role: spec.role.map(|role| role.name.to_owned()),
        cadence_kind: spec.cadence.kind().to_owned(),
        cadence_secs: spec.cadence.cadence_secs(),
        record_interval_secs: spec.record_interval_secs(),
        lease_timeout_secs: spec.lease_timeout_secs(),
        ..WorkerRow::default()
    }
}

impl WorkerRecord {
    pub(super) fn from_parts(
        spec: WorkerSpec,
        sink: Option<Sink>,
        queue: Arc<WriteQueue>,
        row: WorkerRow,
        seeded: bool,
    ) -> Self {
        let writes = sink.is_some();
        Self::build(spec, sink, queue, row, seeded, writes)
    }

    fn build(
        spec: WorkerSpec,
        sink: Option<Sink>,
        queue: Arc<WriteQueue>,
        row: WorkerRow,
        seeded: bool,
        writes: bool,
    ) -> Self {
        let held = Held {
            before_finished: row.last_finished_at,
            before_window: row.last_window_start,
            row,
            last_write: None,
            written: None,
            seeded,
            pending_finish: None,
            hours: HourCounts::default(),
            run_started: None,
            run_generation: 0,
            run_wake: None,
        };
        let record = Self {
            inner: Arc::new(Inner {
                spec,
                writes,
                sink,
                queue,
                held: Mutex::new(held),
            }),
        };
        super::hours::register(&record);
        record
    }

    pub fn detached(spec: WorkerSpec) -> Self {
        Self::from_parts(spec, None, queue().clone(), blank_row(&spec), false)
    }

    pub fn name(&self) -> &'static str {
        self.inner.spec.name
    }

    pub fn spec(&self) -> WorkerSpec {
        self.inner.spec
    }

    pub fn row(&self) -> WorkerRow {
        self.held().row.clone()
    }

    pub fn last_finished(&self) -> Option<DateTime<Utc>> {
        self.held().row.last_finished_at
    }

    pub fn last_window_start(&self) -> Option<DateTime<Utc>> {
        self.held().row.last_window_start
    }

    pub fn last_skip(&self) -> Option<String> {
        self.held().row.last_skip.clone()
    }

    pub async fn due(&self, now: DateTime<Utc>) -> Option<DueReason> {
        self.resend_pending().await;
        match self.inner.spec.cadence {
            Cadence::Every(every) => due_every(every, self.last_finished(), now),
            _ => None,
        }
    }

    pub fn started(&self) {
        let now = now_micros();
        let mut held = self.held();
        held.run_started = Some(now);
        held.run_generation = held.run_generation.wrapping_add(1);
        held.row.last_started_at = Some(now);
        held.row.last_outcome = Some("started".to_owned());
        held.row.clear_skip();
        if let Some(wake) = held.run_wake.take() {
            wake.abort();
        }
        if let Some(deadline) = self.idle_start_deadline(&held) {
            let inner = Arc::downgrade(&self.inner);
            let generation = held.run_generation;
            let wake = tokio::spawn(async move {
                tokio::time::sleep_until(deadline).await;
                if let Some(inner) = inner.upgrade() {
                    let record = WorkerRecord { inner };
                    let mut held = record.held();
                    if held.run_started.is_some() && held.run_generation == generation {
                        record.publish(&mut held, false);
                        held.run_wake = None;
                    }
                }
            });
            held.run_wake = Some(wake.abort_handle());
        } else {
            self.publish(&mut held, false);
        }
    }

    pub fn quiet_until(&self, until: DateTime<Utc>) {
        self.change(|row| row.quiet_until = Some(until));
    }

    pub fn waiting(&self) {
        self.change(|row| {
            row.last_outcome = Some("waiting".to_owned());
            row.clear_skip();
        });
    }

    pub fn alive(&self) {
        self.change(|_| {});
    }

    pub async fn ran(&self, ran: Ran) {
        self.count(|hours| {
            hours.runs += 1;
            if ran.empty {
                hours.empty_runs += 1;
            }
        });
        let outcome = if ran.empty { "ran_empty" } else { "ran" };
        self.finish(outcome, ran, None, None).await;
    }

    pub async fn failed(&self, error: &str, ran: Ran) {
        self.count(|hours| hours.failures += 1);
        self.finish("failed", ran, Some(error.to_owned()), None)
            .await;
    }

    pub(super) fn held(&self) -> MutexGuard<'_, Held> {
        self.inner
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn count(&self, change: impl FnOnce(&mut super::hours::Counts)) {
        let hour = super::hours::hour_of(Utc::now());
        change(self.held().hours.entry(hour));
    }

    pub(super) fn change(&self, change: impl FnOnce(&mut WorkerRow)) {
        let mut held = self.held();
        change(&mut held.row);
        self.publish(&mut held, false);
    }

    fn idle_start_deadline(&self, held: &Held) -> Option<Instant> {
        if self.inner.spec.cadence.awaited_finish()
            || held.written.as_ref()?.outcome.as_deref() != Some("ran_empty")
        {
            return None;
        }
        let deadline = held.last_write? + write_every(held.row.record_interval_secs);
        (deadline > Instant::now()).then_some(deadline)
    }

    fn publish(&self, held: &mut Held, force: bool) {
        let now = Instant::now();
        held.row.boot_id = current_boot().or(held.row.boot_id);
        let shown = Shown::of(&held.row);
        let changed = held.written.as_ref() != Some(&shown);
        let every = write_every(held.row.record_interval_secs);
        let stale = held
            .last_write
            .is_none_or(|at| now.duration_since(at) >= every);
        if !force && !changed && !stale {
            return;
        }
        held.written = Some(shown);
        held.last_write = Some(now);
        held.row.updated_at = Some(now_micros());
        self.put(held.row.clone());
    }

    fn put(&self, row: WorkerRow) {
        if !self.inner.writes {
            return;
        }
        let Ok(value) = serde_json::to_value(&row) else {
            return;
        };
        self.inner.queue.put(
            RowKey::Worker {
                worker: row.worker.clone(),
            },
            RowValue::Json {
                value,
                expires_at: None,
            },
        );
    }

    pub(super) async fn finish(
        &self,
        outcome: &str,
        ran: Ran,
        error: Option<String>,
        result: Option<RunResult>,
    ) {
        let useful = result.as_ref().is_some_and(|result| result.useful);
        let result = result.and_then(|result| serde_json::to_value(result).ok());
        let finish = {
            let mut held = self.held();
            let now = now_micros();
            held.row.last_finished_at = Some(now);
            held.row.last_outcome = Some(outcome.to_owned());
            held.row.clear_skip();
            held.row.last_result = result.clone();
            if useful {
                held.row.last_useful_at = Some(now);
            }
            held.row.last_due = Some(ran.due.as_str().to_owned());
            held.row.last_window_start = ran.window_start.or(held.row.last_window_start);
            held.row.last_trigger = Some(ran.trigger.as_str().to_owned());
            held.row.last_error = error.clone();
            held.row
                .failing
                .finished(ran.trigger.pass_kind(), error.as_deref(), now);
            held.row.boot_id = current_boot().or(held.row.boot_id);
            if let Some(wake) = held.run_wake.take() {
                wake.abort();
            }
            let started_at = held.run_started.take().filter(|at| *at <= now);
            WorkerFinish {
                worker: held.row.worker.clone(),
                role: held.row.role.clone(),
                boot_id: held.row.boot_id,
                cadence_kind: held.row.cadence_kind.clone(),
                cadence_secs: held.row.cadence_secs,
                record_interval_secs: held.row.record_interval_secs,
                lease_timeout_secs: held.row.lease_timeout_secs,
                started_at,
                finished_at: now,
                outcome: outcome.to_owned(),
                due: ran.due.as_str().to_owned(),
                window_start: ran.window_start,
                trigger: ran.trigger.as_str().to_owned(),
                error,
                result,
                useful_at: useful.then_some(now),
                failing: held.row.failing.clone(),
                before_finished: held.before_finished,
                before_window: held.before_window,
                seeded: held.seeded,
            }
        };
        if self.inner.spec.cadence.awaited_finish() {
            self.write_finish(finish).await;
        }
        let idle = outcome == "ran_empty"
            && ran.due == DueReason::Scheduled
            && ran.trigger == Trigger::Schedule
            && ran.window_start.is_none()
            && !self.inner.spec.cadence.awaited_finish();
        self.publish(&mut self.held(), !idle);
    }

    async fn write_finish(&self, finish: WorkerFinish) {
        let Some(sink) = &self.inner.sink else {
            return;
        };
        let written = tokio::time::timeout(
            FINISH_DEADLINE,
            sink.persist.finish_worker(sink.machine, &finish),
        )
        .await;
        match written {
            Ok(Ok(_)) => self.held().pending_finish = None,
            Ok(Err(error)) => self.keep_pending(finish, &error.to_string()),
            Err(_) => self.keep_pending(finish, "timed out"),
        }
    }

    fn keep_pending(&self, finish: WorkerFinish, reason: &str) {
        tracing::warn!(
            worker = self.name(),
            reason,
            "a worker's finished run was not saved yet; it is sent again before the next run"
        );
        self.held().pending_finish = Some(finish);
    }

    async fn resend_pending(&self) {
        let pending = self.held().pending_finish.clone();
        if let Some(finish) = pending {
            self.write_finish(finish).await;
        }
    }
}

pub fn write_every(record_interval_secs: i32) -> Duration {
    let half = u64::try_from(record_interval_secs / 2).unwrap_or(0);
    WRITE_AT_MOST_EVERY.min(Duration::from_secs(half.max(1)))
}

pub fn now_micros() -> DateTime<Utc> {
    use chrono::SubsecRound;
    Utc::now().trunc_subsecs(6)
}

#[cfg(any(test, feature = "test-seams"))]
impl WorkerRecord {
    pub fn writing_to(spec: WorkerSpec, queue: Arc<WriteQueue>) -> Self {
        Self::build(spec, None, queue, blank_row(&spec), false, true)
    }

    pub fn counts_for_tests(&self) -> super::hours::Counts {
        *self.held().hours.entry(super::hours::hour_of(Utc::now()))
    }

    pub fn set_last_finished_for_tests(&self, at: DateTime<Utc>) {
        self.held().row.last_finished_at = Some(at);
    }
}
