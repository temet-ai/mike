use std::collections::BTreeSet;
use std::time::Duration;

use chrono::Utc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::base_state::BaseState;
use crate::llm::side_call::CallRoute;
use crate::llm::{LlmRole, OpenRouterClient};
use crate::mike_state::local;
use crate::scoped_work::Executor;
use crate::session_state::actors::{DAY, PEOPLE_SEATS_AND_CODEX, Policy};
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist;
use crate::store::persistence::llm_admission::FallbackWindow;
use crate::store::persistence::roster_side_call::RosterWindow;
use crate::store::persistence::roster_work::RosterJob;
use crate::worker_state::{Cadence, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};
use run::Stop;

pub mod prompt;
pub(crate) mod run;
mod state_fact;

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

    async fn fill_slots(&self, running: &mut JoinSet<Result<bool, Stop>>, record: &WorkerRecord) {
        if running.len() >= MAX_CONCURRENT {
            return;
        }
        let jobs = match self.claim(MAX_CONCURRENT - running.len()).await {
            Ok(jobs) => jobs,
            Err(refusal) => {
                record.refused(refusal);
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
        running: &mut JoinSet<Result<bool, Stop>>,
        generation: &mut crate::change_feed::Generation,
        record: &WorkerRecord,
    ) -> bool {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            Some(outcome) = running.join_next(), if !running.is_empty() => {
                let outcome = outcome.unwrap_or_else(|_| Err(Stop::Failed("execution_stopped_uncertain".to_owned())));
                Self::record_completion(record, outcome).await;
            }
            changed = self.state.change_feed.wait_for_change(WATCHED, *generation, PASS_EVERY) => {
                *generation = changed;
                if !running.is_empty() { record.alive(); }
            }
        }
        true
    }

    async fn record_completion(record: &WorkerRecord, outcome: Result<bool, Stop>) {
        match outcome {
            Ok(updated) => record.ran(Ran::event(!updated)).await,
            Err(Stop::Refused { .. }) => record.skipped(Skip::CallLimitReached),
            Err(Stop::Failed(reason)) => record.failed(&reason, Ran::event(true)).await,
        }
    }

    fn links_accounted_for(&self, route: Option<&CallRoute>) -> BTreeSet<String> {
        let settings = self.state.in_force.settings();
        state_fact::links_accounted_for(
            &settings.side_call_models,
            &settings.side_call_models_off,
            route,
        )
    }

    async fn fallback_window(&self, route: &CallRoute) -> Result<Option<FallbackWindow>, Skip> {
        if route.runs_locally || route.runs_on.is_none() {
            return Ok(None);
        }
        self.persist
            .side_call_fallback_window(route.fallback_limit)
            .await
            .map(Some)
            .map_err(|error| {
                tracing::warn!(%error, "side_call_roster: could not read the shared call allowance");
                Skip::StateUnavailable
            })
    }

    async fn claim(&self, slots: usize) -> Result<Vec<RosterJob>, Refusal> {
        if !self.state.in_force.toggles().side_calls {
            local::note_with_links(state_fact::off(Utc::now()), self.links_accounted_for(None));
            return Err(Skip::ToggleOff.into());
        }
        let route = self.chain().await.call_route();
        let window = self.fallback_window(&route).await;
        let known = window.as_ref().ok().and_then(Option::as_ref);
        local::note_with_links(
            state_fact::running(&route, known, Utc::now()),
            self.links_accounted_for(Some(&route)),
        );
        let machine = self.persist.host_machine().ok_or(Skip::NoHostMachine)?;
        let boot_id = crate::mike_state::current_boot().ok_or(Skip::NoBootId)?;
        self.persist.executor_admission(REQUIREMENTS).await?;
        let slots = claimable(slots, &route, window?.as_ref())?;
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
                Skip::NoTarget.into()
            })
    }
}

fn claimable(
    slots: usize,
    route: &CallRoute,
    window: Option<&FallbackWindow>,
) -> Result<usize, Skip> {
    if route.runs_on.is_none() {
        return Err(Skip::BreakerOpen);
    }
    let Some(window) = window else {
        return Ok(slots);
    };
    match slots.min(window.calls_left() as usize) {
        0 => Err(Skip::CallLimitReached),
        allowed => Ok(allowed),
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

#[cfg(test)]
#[path = "claim_size_tests.rs"]
mod claim_size_tests;
