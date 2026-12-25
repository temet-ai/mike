use crate::store::persistence::web_repo::WebPersist as _;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::mike_state::InForce;
use crate::state::AppState;
use crate::store::persistence::wright::FollowupLimits;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_state::{Cadence, DueReason, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};

pub(crate) mod body;
pub(crate) mod context;
pub(crate) mod file;
pub(crate) mod follow;
pub(crate) mod handoff;
pub(crate) mod landed;
pub(crate) mod prompt;
pub(crate) mod quiet;
pub(crate) mod recurring;
pub(crate) mod runner;
pub(crate) mod sessions;
pub(crate) mod tick;

#[cfg(test)]
mod fakes_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod follow_tests;
#[cfg(test)]
mod handoff_tests;
#[cfg(test)]
mod landed_tests;
#[cfg(test)]
mod parse_tests;
#[cfg(test)]
mod week_tests;

use context::{FollowupContext, Here, gh_ready};
use runner::{ProcessRunner, StepError};
use sessions::LedgerSessions;

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::WRIGHT_FOLLOWUPS;
const TICK: Duration = Duration::from_secs(60);
const TOGGLE_POLL: Duration = Duration::from_secs(15);
pub const WORKER: WorkerSpec =
    WorkerSpec::new("wright_followups", Cadence::Every(TICK)).role(LEASE_ROLE);

#[derive(Debug, thiserror::Error)]
pub(crate) enum FollowupError {
    #[error(transparent)]
    Persist(#[from] PersistError),
    #[error(transparent)]
    Step(#[from] StepError),
    #[error("{0}")]
    Output(String),
}

type LiveContext = FollowupContext<ProcessRunner, LedgerSessions>;

pub(crate) struct Worker {
    persist: PersistHandle,
    ctx: Option<LiveContext>,
    last_unavailable: Option<String>,
}

fn note_unavailable(last: &mut Option<String>, reason: String) {
    if last.as_deref() != Some(reason.as_str()) {
        tracing::info!(reason = %reason, "wright follow-ups: this machine cannot do the work");
        *last = Some(reason);
    }
}

impl Worker {
    pub(crate) fn new(persist: PersistHandle) -> Self {
        Self {
            persist,
            ctx: None,
            last_unavailable: None,
        }
    }

    async fn limits(&self) -> Option<FollowupLimits> {
        match self.persist.web().wright_followup_limits().await {
            Ok(limits) => Some(limits),
            Err(e) => {
                tracing::warn!(error = %e, "wright follow-ups: the limits cannot be read");
                None
            }
        }
    }

    async fn ready(&mut self, limits: &FollowupLimits) -> Result<(), String> {
        if self.ctx.is_none() {
            gh_ready(&ProcessRunner).await?;
            self.ctx = Some(FollowupContext {
                persist: self.persist.clone(),
                runner: ProcessRunner,
                sessions: LedgerSessions {
                    persist: self.persist.clone(),
                },
                here: Here::detect().await,
            });
        }
        match &self.ctx {
            Some(ctx) => ctx
                .here
                .unreachable(&limits.fixers, &limits.fix_host)
                .map_or(Ok(()), Err),
            None => Err("the follow-up context was not built".to_owned()),
        }
    }

    async fn iteration(&mut self, record: &WorkerRecord) {
        let Some(limits) = self.limits().await else {
            return;
        };
        if let Err(reason) = self.ready(&limits).await {
            note_unavailable(&mut self.last_unavailable, reason.clone());
            return record.refused(Refusal::cannot_serve(reason));
        }
        self.last_unavailable = None;
        let Some(ctx) = self.ctx.as_ref() else {
            return;
        };
        if let Err(refusal) = self.persist.worker_role_admission(LEASE_ROLE, TICK).await {
            return record.refused(refusal);
        }
        record.started();
        let report = tick::tick(ctx, &limits).await;
        tick::log_tick(&report);
        let ran = Ran::scheduled(!tick::changed(&report), DueReason::Scheduled);
        record.ran(ran).await;
    }
}

pub(crate) async fn step(
    worker: &mut Worker,
    toggles: &InForce,
    record: &WorkerRecord,
) -> Duration {
    if toggles.toggles().wright {
        worker.iteration(record).await;
        TICK
    } else {
        record.skipped(Skip::ToggleOff);
        TOGGLE_POLL
    }
}

async fn run(mut worker: Worker, toggles: InForce, shutdown: CancellationToken) {
    let record = crate::worker_state::record(Some(&worker.persist), WORKER).await;
    loop {
        let pause = step(&mut worker, &toggles, &record).await;
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep(pause) => {}
        }
    }
}

pub fn spawn_followups_worker(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        return tracing::debug!("wright follow-ups: not spawning without persistence");
    };
    let worker = Worker::new(persist);
    let toggles = state.in_force.clone();
    state.tracker.spawn(run(worker, toggles, state.shutdown()));
    tracing::info!(
        tick_secs = TICK.as_secs(),
        "wright follow-ups: worker spawned; it idles while the wright toggle is off"
    );
}
