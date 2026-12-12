use std::time::Duration;

use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::base_state::BaseState;
use crate::llm::{LlmRole, OpenRouterClient};
use crate::scoped_work::Executor;
use crate::session_state::actors::{DAY, PEOPLE_SEATS_AND_CODEX, Policy};
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist;
use crate::store::persistence::roster_side_call::RosterWindow;
use crate::store::persistence::roster_work::RosterJob;
use crate::worker_state::{Cadence, Ran, Skip, WorkerRecord, WorkerSpec};

pub mod prompt;
mod run;

pub const POLICY: Policy = Policy::new("roster_side_call", PEOPLE_SEATS_AND_CODEX)
    .within(DAY)
    .skipping_ended();

const REQUIREMENTS: &crate::worker_roles::RoleSpec = &crate::worker_roles::SIDE_CALL_ROSTER;
const PASS_EVERY: Duration = Duration::from_secs(60);
const WATCHED: &[RowChangedTable] = &[RowChangedTable::SessionWork];
const MAX_CONCURRENT: usize = 4;
const CALL_TIMEOUT: Duration = Duration::from_secs(60);

pub const WORKER: WorkerSpec = WorkerSpec::new(
    "side_call_roster",
    Cadence::Event {
        backstop: Some(PASS_EVERY),
    },
);

pub(crate) const WINDOW: RosterWindow = RosterWindow {
    lookback_hours: 6,
    settle_secs: 120,
    min_gap_minutes: 15,
    limit: 4,
    kinds: POLICY.kinds,
};

pub fn spawn_roster_worker(state: &BaseState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("side_call_roster: no persistence; not spawning");
        return;
    };
    let worker = Worker {
        persist,
        state: state.clone(),
    };
    state.tracker.spawn(worker.run(state.shutdown()));
    tracing::info!("side_call_roster: spawned");
}

#[derive(Clone)]
struct Worker {
    persist: PersistHandle,
    state: BaseState,
}

impl Worker {
    async fn run(self, shutdown: CancellationToken) {
        self.release_legacy_lease().await;
        let record = crate::worker_state::record(Some(&self.persist), WORKER).await;
        let mut running = JoinSet::new();
        let mut generation = 0;
        loop {
            self.fill_slots(&mut running, &record).await;
            if !self
                .next_activity(&shutdown, &mut running, &mut generation, &record)
                .await
            {
                break;
            }
        }
    }

    async fn release_legacy_lease(&self) {
        if let Some(machine) = self.persist.host_machine()
            && let Err(error) = self
                .persist
                .release_llm_worker_lease(REQUIREMENTS.name, machine)
                .await
        {
            tracing::warn!(%error, "obsolete roster role lease was not released");
        }
    }

    async fn fill_slots(&self, running: &mut JoinSet<Result<bool, String>>, record: &WorkerRecord) {
        if running.len() >= MAX_CONCURRENT {
            return;
        }
        let jobs = match self.claim(MAX_CONCURRENT - running.len()).await {
            Ok(jobs) => jobs,
            Err(skip) => {
                record.skipped(skip);
                return;
            }
        };
        if !jobs.is_empty() {
            record.started();
        }
        for job in jobs {
            let worker = self.clone();
            running.spawn(async move { worker.run_job(job).await });
        }
        if running.is_empty() {
            record.waiting();
        }
    }

    async fn next_activity(
        &self,
        shutdown: &CancellationToken,
        running: &mut JoinSet<Result<bool, String>>,
        generation: &mut crate::change_feed::Generation,
        record: &WorkerRecord,
    ) -> bool {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            Some(outcome) = running.join_next(), if !running.is_empty() => {
                let outcome = outcome.unwrap_or_else(|_| Err("execution_stopped_uncertain".to_owned()));
                Self::record_completion(record, outcome).await;
            }
            changed = self.state.change_feed.wait_for_change(WATCHED, *generation, PASS_EVERY) => {
                *generation = changed;
                if !running.is_empty() { record.alive(); }
            }
        }
        true
    }

    async fn record_completion(record: &WorkerRecord, outcome: Result<bool, String>) {
        match outcome {
            Ok(updated) => record.ran(Ran::event(!updated)).await,
            Err(reason) => record.failed(&reason, Ran::event(true)).await,
        }
    }

    async fn claim(&self, slots: usize) -> Result<Vec<RosterJob>, Skip> {
        if !self.state.in_force.toggles().side_calls {
            return Err(Skip::ToggleOff);
        }
        let machine = self.persist.host_machine().ok_or(Skip::NoHostMachine)?;
        let boot_id = crate::mike_state::current_boot().ok_or(Skip::NoBootId)?;
        if !self.persist.may_execute_worker(REQUIREMENTS).await {
            return Err(Skip::CannotServe);
        }
        let window = RosterWindow {
            limit: i64::try_from(slots).unwrap_or(1),
            ..WINDOW
        };
        self.persist
            .launch()
            .claim_roster_work(Executor { machine, boot_id }, window)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "side_call_roster: could not claim session work");
                Skip::NoTarget
            })
    }
}

pub fn build_client(state: &BaseState, model: &str) -> Option<OpenRouterClient> {
    let config = state.config();
    let base = OpenRouterClient::new(
        String::new(),
        model.to_owned(),
        Some(config.steerer.openrouter_base_url.clone()),
        Some(CALL_TIMEOUT),
    )
    .ok()?
    .with_attribution(LlmRole::SideCall, state.llm_usage_sink.as_ref());
    crate::llm::key::effective_client(&base, &state.steerer_openrouter_key)
}
