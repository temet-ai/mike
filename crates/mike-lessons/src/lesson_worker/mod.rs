pub mod action_record;
pub mod cache_worker;
pub mod consolidation_worker;
pub(crate) mod cutoff;
pub mod gc;
pub mod nightly;
#[cfg(test)]
mod project_work_tests;
pub mod refresh;
pub mod relevance;
pub mod session_consolidation;
pub mod snapshot;
pub mod vector_repair;
#[cfg(test)]
pub mod vector_repair_tests;

#[cfg(test)]
pub mod session_consolidation_tests;
#[cfg(test)]
mod shared_coverage_db_tests;
#[cfg(test)]
mod snapshot_db_tests;
#[cfg(test)]
pub mod snapshot_tests;

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, Utc};
use tokio_util::sync::CancellationToken;

use crate::analysis::EmbeddingService;
use crate::lessons_settings::LessonWorkerConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::worker_roles::LESSON_UPKEEP;
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerRecord, WorkerSpec};

use cutoff::NightlyHour;
use nightly::Upkeep;

pub use crate::lesson_cache::{InjectableLesson, LessonCache, LessonRoute, LessonSnapshot};

const TICK_EVERY: Duration = Duration::from_secs(30);

pub const WORKER: WorkerSpec =
    WorkerSpec::new("lesson_worker", Cadence::Every(TICK_EVERY)).role(&LESSON_UPKEEP);

pub fn spawn_lesson_worker(state: &AppState) {
    let Some(persist) = state.persist.clone() else {
        tracing::debug!("lesson_worker: persistence not wired — skipping spawn");
        return;
    };
    let worker = LessonWorker {
        persist,
        embedding: state.embedding_service(),
        live_config: state.live_config.clone(),
        cache: state.lesson_cache.clone(),
        toggles: state.in_force.clone(),
    };
    state.tracker.spawn(worker.run(state.shutdown()));
}

fn live_worker_config(live_config: &crate::config::live::LiveConfig) -> LessonWorkerConfig {
    live_config.load().sections.get::<LessonWorkerConfig>()
}

struct LessonWorker {
    persist: PersistHandle,
    embedding: EmbeddingService,
    live_config: Arc<crate::config::live::LiveConfig>,
    cache: LessonCache,
    toggles: crate::mike_state::InForce,
}

#[derive(Default)]
struct LoopState {
    last_gc: Option<Instant>,
    upkept: Option<DateTime<Utc>>,
    repair: vector_repair::EmbeddingWork,
}

impl LessonWorker {
    async fn run(self, shutdown: CancellationToken) {
        tracing::info!("lesson_worker: starting");
        let record = crate::worker_state::record(Some(&self.persist), WORKER).await;
        let mut state = LoopState::default();
        let mut ticks = tokio::time::interval(TICK_EVERY);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => return,
                _ = ticks.tick() => self.tick(&mut state, &record).await,
            }
        }
    }

    async fn tick(&self, state: &mut LoopState, record: &WorkerRecord) {
        if !self.toggles.toggles().lesson_worker {
            record.skipped(Skip::ToggleOff);
            return;
        }
        record.started();
        self.keep_up(state).await;
        state.repair.repair(&self.persist, &self.embedding).await;
        let snapshot = self.cache.load_full();
        relevance::refresh(
            &snapshot.relevance,
            &self.embedding,
            &self.persist,
            &snapshot,
        )
        .await;
        record
            .ran(Ran::scheduled(false, DueReason::Scheduled))
            .await;
    }

    async fn keep_up(&self, state: &mut LoopState) {
        let admission = self
            .persist
            .worker_role_admission(&LESSON_UPKEEP, TICK_EVERY)
            .await;
        if admission.is_err() {
            return;
        }
        let config = live_worker_config(&self.live_config);
        if let Some(hour) = NightlyHour::around(&Local::now(), config.nightly_consolidation_hour) {
            self.upkeep_once(state, hour.last).await;
        }
        self.remove_expired(state, &config).await;
    }

    async fn upkeep_once(&self, state: &mut LoopState, cutoff: DateTime<Utc>) {
        if state.upkept == Some(cutoff) {
            return;
        }
        match nightly::upkeep_step(&self.persist, cutoff, "schedule").await {
            Ok(Upkeep::Finished | Upkeep::AlreadyRan) => state.upkept = Some(cutoff),
            Ok(Upkeep::HeldElsewhere) => {}
            Err(error) => {
                tracing::warn!(%error, %cutoff, "lesson_worker: upkeep failed; tried again next tick");
            }
        }
    }

    async fn remove_expired(&self, state: &mut LoopState, config: &LessonWorkerConfig) {
        let every = Duration::from_secs(config.gc_interval_secs.max(1));
        if state.last_gc.is_some_and(|last| last.elapsed() < every) {
            return;
        }
        match gc::run_gc(&self.persist).await {
            Ok(true) => state.last_gc = Some(Instant::now()),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, "lesson_worker: expired lessons not removed; tried again next tick");
            }
        }
    }
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn refresh_lesson_cache(state: &AppState) {
    let Some(persist) = state.persist.as_ref() else {
        return;
    };
    refresh::refresh_lesson_cache_inner(persist, &state.lesson_cache).await;
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn nightly_once(state: &AppState) -> Result<(), crate::store::persistence::PersistError> {
    use crate::store::persistence::lessons_repo::LessonsPersist as _;
    use crate::store::persistence::project_work::Purpose;

    let Some(persist) = state.persist.as_ref() else {
        return Ok(());
    };
    let cutoff: DateTime<Utc> = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(persist.pool())
        .await?;
    let max_lessons = live_worker_config(&state.live_config).max_lessons_per_project;
    let projects = persist
        .lessons()
        .waiting_projects(Purpose::DailyToLongTerm, cutoff)
        .await?;
    for project in projects {
        let mut tx = persist.pool().begin().await?;
        nightly::project_step(persist, &mut tx, project, cutoff, max_lessons).await?;
        tx.commit().await?;
    }
    nightly::upkeep_step(persist, cutoff, "manual").await?;
    Ok(())
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn gc_once(state: &AppState) -> Result<(), crate::store::persistence::PersistError> {
    if let Some(persist) = state.persist.as_ref() {
        gc::run_gc(persist).await?;
    }
    Ok(())
}
