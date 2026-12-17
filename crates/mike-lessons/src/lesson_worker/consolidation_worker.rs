use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::analysis::EmbeddingService;
use crate::change_feed::{ChangeFeed, Generation};
use crate::config::live::LiveConfig;
use crate::lessons_settings::LessonWorkerConfig;
use crate::machine_state::{self, Capability, CapabilityRow};
use crate::mike_state::InForce;
use crate::scoped_work::Executor;
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_work::{Claim, Ready};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_roles::{LESSON_CONSOLIDATION, LESSON_UPKEEP};
use crate::worker_state::{Cadence, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};

use super::cutoff::NightlyHour;
use super::nightly::consolidate_night;
use super::session_consolidation::{Pass, PassOptions, consolidate_project};

const PASS_EVERY: Duration = Duration::from_secs(30);
const WATCHED: &[RowChangedTable] = &[RowChangedTable::Lessons];
const MAX_CONCURRENT: usize = 2;
const BATCH: i64 = 50;

pub const WORKER: WorkerSpec = WorkerSpec::new(
    "lesson_consolidation",
    Cadence::Event {
        backstop: Some(PASS_EVERY),
    },
);

pub fn spawn_lesson_consolidation(state: &AppState) {
    let Some(persist) = state.persist.clone() else {
        tracing::debug!("lesson_consolidation: no persistence; not spawning");
        return;
    };
    let worker = Worker {
        persist,
        embedding: state.embedding_service(),
        live_config: state.live_config.clone(),
        toggles: state.in_force.clone(),
        feed: state.change_feed.clone(),
        batch: BATCH,
    };
    state.tracker.spawn(worker.run(state.shutdown()));
}

#[derive(Clone)]
pub struct Worker {
    pub persist: PersistHandle,
    pub embedding: EmbeddingService,
    pub live_config: Arc<LiveConfig>,
    pub toggles: InForce,
    pub feed: ChangeFeed,
    pub batch: i64,
}

#[derive(Debug)]
pub enum Job {
    Day {
        claim: Claim,
        options: PassOptions,
    },
    Night {
        claim: Claim,
        cutoff: DateTime<Utc>,
        max_lessons: i64,
    },
}

impl Job {
    fn claim(&self) -> &Claim {
        match self {
            Self::Day { claim, .. } | Self::Night { claim, .. } => claim,
        }
    }
}

type Outcome = Result<bool, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Timing {
    idle_secs: u64,
    nightly_hour: u8,
}

impl Timing {
    fn of(config: &LessonWorkerConfig) -> Self {
        Self {
            idle_secs: config.session_consolidation_idle_secs,
            nightly_hour: config.nightly_consolidation_hour,
        }
    }

    fn idle(self) -> Ready {
        let secs = i64::from(u32::try_from(self.idle_secs).unwrap_or(u32::MAX));
        Ready::AfterIdle(chrono::Duration::seconds(secs))
    }
}

impl Worker {
    pub async fn run(self, shutdown: CancellationToken) {
        let record = crate::worker_state::record(Some(&self.persist), WORKER).await;
        let mut running = JoinSet::new();
        let mut generation = 0;
        let mut timing = Timing::of(&self.config());
        loop {
            let current = Timing::of(&self.config());
            if current != timing {
                self.persist.lessons().forget_idle_projects();
                timing = current;
            }
            self.fill_slots(&mut running, &record).await;
            if !self
                .next_activity(&shutdown, &mut running, &mut generation, &record)
                .await
            {
                return;
            }
        }
    }

    fn config(&self) -> LessonWorkerConfig {
        super::live_worker_config(&self.live_config)
    }

    async fn fill_slots(&self, running: &mut JoinSet<Outcome>, record: &WorkerRecord) {
        let slots = MAX_CONCURRENT.saturating_sub(running.len());
        if slots == 0 {
            return;
        }
        let jobs = match self.executor() {
            Ok(executor) => self.claim(executor, slots).await,
            Err(refusal) => Err(refusal),
        };
        match jobs {
            Ok(jobs) if jobs.is_empty() && running.is_empty() => record.waiting(),
            Ok(jobs) => {
                if !jobs.is_empty() {
                    record.started();
                }
                for job in jobs {
                    let worker = self.clone();
                    running.spawn(async move { worker.perform(job).await });
                }
            }
            Err(refusal) if running.is_empty() => record.refused(refusal),
            Err(_) => {}
        }
    }

    async fn next_activity(
        &self,
        shutdown: &CancellationToken,
        running: &mut JoinSet<Outcome>,
        generation: &mut Generation,
        record: &WorkerRecord,
    ) -> bool {
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            Some(outcome) = running.join_next(), if !running.is_empty() => {
                let outcome = outcome.unwrap_or_else(|error| Err(format!("the pass stopped: {error}")));
                match outcome {
                    Ok(changed) => record.ran(Ran::event(!changed)).await,
                    Err(reason) => record.failed(&reason, Ran::event(true)).await,
                }
            }
            changed = self.feed.wait_for_change(WATCHED, *generation, PASS_EVERY) => {
                *generation = changed;
                if !running.is_empty() { record.alive(); }
            }
        }
        true
    }

    fn executor(&self) -> Result<Executor, Refusal> {
        if !self.toggles.toggles().lesson_worker {
            return Err(Skip::ToggleOff.into());
        }
        let machine = self.persist.host_machine().ok_or(Skip::NoHostMachine)?;
        let boot_id = crate::mike_state::current_boot().ok_or(Skip::NoBootId)?;
        Ok(Executor { machine, boot_id })
    }

    async fn may_embed(&self) -> Result<(), Refusal> {
        if let Some(reason) = self.embedding.unavailable_reason() {
            return Err(Refusal::cannot_serve(reason));
        }
        self.persist.executor_admission(&LESSON_CONSOLIDATION).await
    }

    pub async fn claim(&self, executor: Executor, slots: usize) -> Result<Vec<Job>, Refusal> {
        let config = self.config();
        let refused = self.may_embed().await.err();
        let mut jobs = Vec::new();
        if refused.is_none() {
            jobs = self.claim_day(executor, &config, slots).await?;
        }
        let left = slots.saturating_sub(jobs.len());
        if left > 0
            && self
                .persist
                .executor_admission(&LESSON_UPKEEP)
                .await
                .is_ok()
        {
            jobs.extend(self.claim_night(executor, &config, left).await?);
        }
        match refused {
            Some(refusal) if jobs.is_empty() => Err(refusal),
            _ => Ok(jobs),
        }
    }

    async fn claim_day(
        &self,
        executor: Executor,
        config: &LessonWorkerConfig,
        slots: usize,
    ) -> Result<Vec<Job>, Refusal> {
        let options = PassOptions {
            dedup_threshold: config.dedup_threshold,
            batch: self.batch,
        };
        let claims = self
            .claim_due(executor, Timing::of(config).idle(), slots)
            .await?;
        Ok(claims
            .into_iter()
            .map(|claim| Job::Day { claim, options })
            .collect())
    }

    async fn claim_night(
        &self,
        executor: Executor,
        config: &LessonWorkerConfig,
        slots: usize,
    ) -> Result<Vec<Job>, Refusal> {
        let Some(hour) = NightlyHour::around(&Local::now(), config.nightly_consolidation_hour)
        else {
            return Ok(Vec::new());
        };
        let ready = Ready::Nightly {
            cutoff: hour.last,
            next: hour.next,
        };
        let claims = self.claim_due(executor, ready, slots).await?;
        Ok(claims
            .into_iter()
            .map(|claim| Job::Night {
                claim,
                cutoff: hour.last,
                max_lessons: config.max_lessons_per_project,
            })
            .collect())
    }

    async fn claim_due(
        &self,
        executor: Executor,
        ready: Ready,
        slots: usize,
    ) -> Result<Vec<Claim>, Refusal> {
        let limit = i64::try_from(slots).unwrap_or(1);
        self.persist
            .lessons()
            .claim_due_projects(executor, ready, limit)
            .await
            .map_err(|error| {
                tracing::warn!(%error, ?ready, "lesson_consolidation: projects not claimed");
                Skip::StateUnavailable.into()
            })
    }

    pub async fn perform(&self, job: Job) -> Outcome {
        let done = match &job {
            Job::Day { claim, options } => self.day(claim, *options).await,
            Job::Night {
                claim,
                cutoff,
                max_lessons,
            } => consolidate_night(&self.persist, claim, *cutoff, *max_lessons)
                .await
                .map(|moved| Ok(moved.is_some())),
        };
        let outcome = match done {
            Ok(outcome) => outcome,
            Err(error) => {
                self.put_back(job.claim(), &error).await;
                Err(error.to_string())
            }
        };
        self.persist.lessons().forget_idle_projects();
        outcome
    }

    async fn day(&self, claim: &Claim, options: PassOptions) -> Result<Outcome, PersistError> {
        let pass = consolidate_project(&self.persist, &self.embedding, claim, options).await?;
        Ok(match pass {
            Pass::Settled { promoted } => Ok(promoted > 0),
            Pass::Waiting { error, .. } => Err(error),
            Pass::Unreachable { error, .. } => {
                self.stand_back(&error).await;
                Err(error)
            }
            Pass::Dropped => Ok(false),
        })
    }

    async fn stand_back(&self, error: &str) {
        let unreachable =
            CapabilityRow::new(Capability::EmbedderEndpoint, false, Some(error.to_owned()));
        crate::logged::ok_or_warn(
            self.persist.record_capabilities(&[unreachable]).await,
            "record that this machine cannot reach the embedder; its next probe finds out",
        );
        machine_state::nudge(Capability::EmbedderEndpoint);
    }

    async fn put_back(&self, claim: &Claim, error: &PersistError) {
        tracing::warn!(
            project_id = claim.project_id,
            %error,
            "lesson_consolidation: a project's step failed and is tried again later"
        );
        crate::logged::ok_or_warn(
            claim.fail(&self.persist, &error.to_string()).await,
            "save the project's retry time; its claim expires on its own",
        );
    }
}
