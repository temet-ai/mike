pub mod declared;
pub(crate) mod delta;
mod execute;
pub mod files;
pub mod frontmatter;
pub mod machine;
pub mod sync;
mod watch;

#[cfg(test)]
pub mod declared_tests;
#[cfg(test)]
pub mod files_tests;
#[cfg(test)]
pub mod frontmatter_tests;
#[cfg(test)]
mod linked_source_db_tests;
#[cfg(test)]
pub mod machine_db_tests;
#[cfg(test)]
pub mod machine_tests;
#[cfg(test)]
pub mod scan_test_support;
#[cfg(test)]
mod sync_conflict_db_tests;
#[cfg(test)]
pub mod sync_db_tests;
#[cfg(test)]
mod sync_restart_db_tests;

use std::path::PathBuf;
use std::time::Duration;

use crate::scoped_work::Executor;
use crate::store::models::RowChangedTable;
use crate::store::persistence::{PersistError, knowledge_work as work};
use watch::Watches;

use crate::semantic::KnowledgeState;
use crate::store::persistence::PersistHandle;
use crate::worker_state::{Cadence, Ran, Skip, WorkerRecord, WorkerSpec};

const TICK: Duration = Duration::from_secs(30);

pub const WORKER: WorkerSpec = WorkerSpec::new(
    "knowledge_scan",
    Cadence::Event {
        backstop: Some(TICK),
    },
);

pub fn claude_home() -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(configured));
    }
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".claude"))
}

pub fn spawn_knowledge_scan(state: &KnowledgeState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("knowledge_scan: no persistence, not spawning");
        return;
    };
    let Some(claude_home) = claude_home() else {
        tracing::warn!("knowledge_scan: neither CLAUDE_CONFIG_DIR nor HOME is set, not spawning");
        crate::worker_state::declined(Some(&persist), WORKER, Skip::NoClaudeHome);
        return;
    };
    let base = state.base.clone();
    state.tracker.spawn(async move {
        run(persist, claude_home, base).await;
    });
}

const SLOTS: usize = 4;

struct Worker {
    home: PathBuf,
    db: PersistHandle,
    watches: Watches,
    recovering: bool,
    started: bool,
    pending: Option<serde_json::Value>,
}

async fn run(db: PersistHandle, home: PathBuf, base: crate::base_state::BaseState) {
    let record = crate::worker_state::record(Some(&db), WORKER).await;
    let shutdown = base.shutdown();
    let mut worker = Worker {
        db,
        home,
        watches: Watches::new(),
        recovering: true,
        started: false,
        pending: None,
    };
    tokio::select! {
        _ = shutdown.cancelled() => (),
        () = worker.listen(&base, &record) => (),
    }
}

impl Worker {
    async fn listen(&mut self, base: &crate::base_state::BaseState, record: &WorkerRecord) {
        let mut generation = base.change_feed.generation();
        let mut tasks = Jobs::new();
        loop {
            let Some(executor) = self.executor(record) else {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            };
            let delay = self.schedule(&mut tasks, executor, record).await;
            tokio::select! {
                Some(done) = tasks.join_next(), if !tasks.is_empty() => completed(record,done).await,
                event=self.watches.event(), if self.pending.is_none()=>{
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    self.pending=Some(self.watches.hints(Some(event)));
                }
                next=base.change_feed.wait_for_change(&[RowChangedTable::Locations],generation,delay)=>{
                    generation=next;
                }
            }
        }
    }

    async fn schedule(
        &mut self,
        tasks: &mut Jobs,
        executor: Executor,
        record: &WorkerRecord,
    ) -> Duration {
        match self.fill(tasks, executor).await {
            Ok(true) => {
                record.started();
                Duration::from_millis(100)
            }
            Ok(false) => {
                if tasks.is_empty() {
                    record.waiting();
                } else {
                    record.alive();
                }
                TICK
            }
            Err(e) => {
                record.failed(&e.to_string(), Ran::event(true)).await;
                TICK
            }
        }
    }
}

async fn completed(
    record: &WorkerRecord,
    done: Result<Result<execute::Outcome, PersistError>, tokio::task::JoinError>,
) {
    match done {
        Ok(Ok(out)) if out.failed == 0 => {
            tracing::debug!(
                scanned = out.scanned,
                updated = out.updated,
                bytes = out.bytes,
                "knowledge work completed"
            );
            record.ran(Ran::event(out.updated == 0)).await;
        }
        Ok(Ok(_)) => {
            record
                .failed("knowledge work deferred", Ran::event(true))
                .await
        }
        Ok(Err(e)) => record.failed(&e.to_string(), Ran::event(true)).await,
        Err(e) => record.failed(&e.to_string(), Ran::event(true)).await,
    }
}

type Jobs = tokio::task::JoinSet<Result<execute::Outcome, PersistError>>;

impl Worker {
    fn executor(&self, record: &WorkerRecord) -> Option<Executor> {
        let Some(machine) = self.db.host_machine() else {
            record.skipped(Skip::NoHostMachine);
            return None;
        };
        let Some(boot_id) = crate::mike_state::current_boot() else {
            record.skipped(Skip::NoBootId);
            return None;
        };
        Some(Executor { machine, boot_id })
    }
    async fn fill(&mut self, jobs: &mut Jobs, executor: Executor) -> Result<bool, PersistError> {
        let machine = executor.machine;
        if !self.started {
            let identity = crate::machine_identity::MachineIdentity {
                machine_uuid: machine,
            };
            let merged =
                crate::machine_identity::merge_legacy_at_startup(&self.db, &identity).await;
            work::start(&self.db, machine).await?;
            self.started = merged;
        }
        if self.pending.is_none() {
            self.pending = Some(self.watches.hints(None));
        }
        if let Some(hints) = &self.pending
            && hints.as_array().is_some_and(|a| !a.is_empty())
        {
            work::enqueue(&self.db, machine, hints.clone()).await?;
        }
        self.pending = None;
        if jobs.len() >= SLOTS {
            return Ok(false);
        }
        if self.recovering {
            self.recovering = work::resume(&self.db, executor).await?;
        }
        let jobs_due = work::claim(&self.db, executor, (SLOTS - jobs.len()) as i64).await?;
        let active = !jobs_due.is_empty() || self.recovering;
        for job in jobs_due {
            let home = self.home.clone();
            let db = self.db.clone();
            let prepare = self.watches.prepare(&job, &home);
            jobs.spawn(async move {
                if let Err(error) = tokio::task::spawn_blocking(prepare).await {
                    tracing::warn!(%error,"knowledge watch registration failed");
                }
                execute::run(&db, &home, &job).await
            });
        }
        Ok(active)
    }
}

#[cfg(test)]
mod recovery_db_tests;
#[cfg(test)]
mod work_db_tests;
