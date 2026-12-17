use crate::scoped_work::{Executor, execution};
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::scoped_work::inputs::{Completion, Input};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::store::persistence::{eval_repo::EvalPersist as _, session_claim::Selection};
use crate::worker_roles::{self, RoleSpec};
use crate::worker_state::{Cadence, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

mod left_out;

#[derive(Clone, Copy)]
pub(crate) enum Actor {
    Turn,
    Session,
    Intake,
    Steer,
    Guard,
    Reply,
    Proposal,
    Delivery,
    Followup,
}

const fn record(name: &'static str) -> WorkerSpec {
    WorkerSpec::new(name, Cadence::Event { backstop: None })
}

pub const TURN: WorkerSpec = record("session_job:turn_judge");
pub const SESSION: WorkerSpec = record("session_job:session_judge");
pub const INTAKE: WorkerSpec = record("session_job:steering_intake");
pub const STEER: WorkerSpec = record("session_job:fleet_steerer");
pub const GUARD: WorkerSpec = record("session_job:turn_guard_label");
pub const REPLY: WorkerSpec = record("session_job:reply_label");
pub const PROPOSAL: WorkerSpec = record("session_job:lesson_proposer");
pub const DELIVERY: WorkerSpec = record("session_job:steering_delivery");
pub const FOLLOWUP: WorkerSpec = record("session_job:judge_effect");

impl Actor {
    pub(crate) fn spec(self) -> WorkerSpec {
        match self {
            Self::Turn => TURN,
            Self::Session => SESSION,
            Self::Intake => INTAKE,
            Self::Steer => STEER,
            Self::Guard => GUARD,
            Self::Reply => REPLY,
            Self::Proposal => PROPOSAL,
            Self::Delivery => DELIVERY,
            Self::Followup => FOLLOWUP,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Turn => "turn_judge",
            Self::Session => "session_judge",
            Self::Intake => "steering_intake",
            Self::Steer => "fleet_steerer",
            Self::Guard => "turn_guard_label",
            Self::Reply => "reply_label",
            Self::Proposal => "lesson_proposer",
            Self::Delivery => "steering_delivery",
            Self::Followup => "judge_effect",
        }
    }

    fn enabled(self, state: &AppState) -> bool {
        let t = state.in_force.toggles();
        match self {
            Self::Turn => t.judge_worker,
            Self::Session | Self::Followup => t.session_judge,
            Self::Guard => t.steerer && t.turn_guard,
            Self::Proposal => t.judge_lessons,
            Self::Steer | Self::Intake | Self::Delivery | Self::Reply => t.steerer,
        }
    }

    fn requirements(self) -> Option<&'static RoleSpec> {
        match self {
            Self::Turn => Some(&worker_roles::JUDGE_WORKER),
            Self::Session => Some(&worker_roles::SESSION_JUDGE),
            Self::Intake | Self::Steer => Some(&worker_roles::STEERER),
            Self::Reply | Self::Guard => Some(&worker_roles::EVAL),
            Self::Proposal => Some(&worker_roles::LESSON_PROPOSER),
            Self::Delivery | Self::Followup => None,
        }
    }
}

type Outcome = Result<Completion, PersistError>;

pub(crate) const TURN_WAIT_SECS: i32 = 300;
const SWEEP_EVERY: Duration = Duration::from_secs(15);

pub(crate) fn declined(persist: Option<&PersistHandle>, actors: &[Actor], skip: Skip) {
    for actor in actors {
        crate::worker_state::declined(persist, actor.spec(), skip);
    }
}

pub(crate) fn spawn<F, Fut>(state: &AppState, actor: Actor, execute: F)
where
    F: Fn(AppState, Input) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Outcome> + Send + 'static,
{
    let Some(db) = state.persist.clone() else {
        return;
    };
    let worker = Worker {
        bundles: Default::default(),
        swept: Default::default(),
        state: state.clone(),
        actor,
        db,
    };
    state.tracker.spawn(async move {
        let record = crate::worker_state::find_or_open(Some(&worker.db), actor.spec()).await;
        let mut running = JoinSet::new();
        let mut left_out = left_out::LeftOut::default();
        let shutdown = worker.state.shutdown();
        loop {
            left_out.run_if_due(&worker.db, actor).await;
            let since = worker.state.change_feed.generation();
            if running.len() < 2 {
                match worker.take().await {
                    Ok(Some(job)) => {
                        record.started();
                        let run = worker.clone();
                        let execute = execute.clone();
                        running.spawn(async move { run.process(job, execute).await });
                        continue;
                    }
                    Ok(None) if running.is_empty() => record.waiting(),
                    Err(refusal) if running.is_empty() => record.refused(refusal),
                    _ => record.alive(),
                }
            }
            let wake = worker.state.change_feed.wait_for_change(
                &[RowChangedTable::SessionWork], since, worker.backstop(),
            );
            tokio::select! {
                biased;
                () = shutdown.cancelled() => return,
                Some(done) = running.join_next(), if !running.is_empty() => report(&record, done).await,
                _ = wake => {
                    if !running.is_empty() {
                        record.alive();
                    }
                }
            }
        }
    });
}

#[derive(Clone)]
struct Worker {
    bundles: crate::judge_worker::session_end::live::ConfigMemo,
    swept: Arc<Mutex<Option<Instant>>>,
    actor: Actor,
    state: AppState,
    db: PersistHandle,
}

async fn report(record: &WorkerRecord, result: Result<Outcome, tokio::task::JoinError>) {
    match result {
        Ok(Ok(Completion::Failure(reason))) => record.failed(reason, Ran::event(true)).await,
        Ok(Ok(outcome)) => {
            record
                .ran(Ran::event(!matches!(outcome, Completion::Accepted(..))))
                .await
        }
        Ok(Err(e)) => record.failed(&e.to_string(), Ran::event(true)).await,
        Err(e) => record.failed(&e.to_string(), Ran::event(true)).await,
    }
}

impl Worker {
    fn backstop(&self) -> Duration {
        if matches!(self.actor, Actor::Turn) && self.state.in_force.settings().turn_judge_immediate
        {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(15)
        }
    }

    async fn take(&self) -> Result<Option<Input>, Refusal> {
        if !self.actor.enabled(&self.state) {
            return Err(Skip::ToggleOff.into());
        }
        let machine = self.db.host_machine().ok_or(Skip::NoHostMachine)?;
        let boot_id = crate::mike_state::current_boot().ok_or(Skip::NoBootId)?;
        self.end_turnless_steps().await;
        if let Some(role) = self.actor.requirements() {
            self.db.executor_admission(role).await?;
        }
        self.claim(Executor { machine, boot_id })
            .await
            .map_err(|e| {
                tracing::warn!(actor=self.actor.name(),error = %e, "session claim failed");
                Skip::NoTarget.into()
            })
    }

    async fn claim(&self, executor: Executor) -> Result<Option<Input>, PersistError> {
        let actor = self.actor.name();
        self.db.recover_session_work(actor).await?;
        if matches!(self.actor, Actor::Proposal) {
            return self.claim_proposal(executor).await;
        }
        let mut query = Selection::default();
        let runtime;
        let model;
        if matches!(self.actor, Actor::Session) {
            let config =
                self.state
                    .config()
                    .sections
                    .get::<crate::features_settings::sections::session_judge::SessionJudgeConfig>();
            runtime = crate::judge_worker::resolve_session_judge_runtime(
                &self.state.in_force.settings(),
                &config,
            );
            query.daily_limit = runtime.max_attempts_per_day;
            if runtime.live_bundle_id > 0 {
                let Some(cfg) = crate::judge_worker::session_end::live::load_config(
                    &self.db,
                    &self.bundles,
                    runtime.live_bundle_id,
                )
                .await
                else {
                    return Ok(None);
                };
                model = cfg.model;
                query.model = &model;
                query.rubric = 3;
            } else {
                query.model = &runtime.model;
                query.rubric = i32::try_from(config.rubric_version).unwrap_or(1);
            }
        }
        self.db.eval().claim_input(actor, executor, query).await
    }

    fn sweep_is_due(&self) -> bool {
        let mut swept = self.swept.lock().unwrap_or_else(PoisonError::into_inner);
        let due = swept.is_none_or(|at| at.elapsed() >= SWEEP_EVERY);
        if due {
            *swept = Some(Instant::now());
        }
        due
    }

    async fn end_turnless_steps(&self) {
        if !matches!(self.actor, Actor::Steer)
            || self.state.config().steerer.force_fire
            || !self.sweep_is_due()
        {
            return;
        }
        let ended = self.db.eval().end_turnless_steps(TURN_WAIT_SECS).await;
        crate::logged::ok_or_warn(ended, "session_jobs.end_turnless_steps");
    }

    async fn claim_proposal(&self, executor: Executor) -> Result<Option<Input>, PersistError> {
        if !self.db.eval().correction_is_due().await? {
            return Ok(None);
        }
        let hooks = self.state.lesson_hooks();
        match hooks.proposal_allowance(&self.db).await {
            Some(allowance) => self.db.eval().claim_proposal(executor, allowance).await,
            None => Ok(None),
        }
    }

    async fn process<F, Fut>(&self, job: Input, execute: F) -> Outcome
    where
        F: Fn(AppState, Input) -> Fut,
        Fut: Future<Output = Outcome>,
    {
        let result = execution::scoped(&self.db, &job, async {
            let future = execute(self.state.clone(), job.clone());
            match tokio::time::timeout(Duration::from_secs(240), future).await {
                Ok(Ok(done)) => done,
                Ok(Err(error)) => {
                    tracing::warn!(actor = self.actor.name(), work_id = job.claim.id, %error, "session input failed");
                    Completion::Failure("execution_failed")
                }
                Err(_) => Completion::Failure("execution_timeout_uncertain"),
            }
        }).await;
        if !matches!(result, Completion::Accepted(..)) {
            job.finish(&self.db, result).await?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
