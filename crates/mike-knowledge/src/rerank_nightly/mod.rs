use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
pub mod candidates;
#[cfg(test)]
pub mod candidates_tests;
pub mod first_ten;
pub mod grade;
#[cfg(test)]
mod grade_tests;
pub mod load;
#[cfg(test)]
pub mod load_tests;
pub mod part;
#[cfg(test)]
mod part_tests;
pub mod records;
pub mod run_now;
pub mod search_decide;
pub mod tune;
pub mod used_results;

pub use part::{NightSettings, PAIRS, ROLE, WORKER, part};
pub use records::Records;
pub use run_now::{RunNow, run_pass_now};

use chrono::{DateTime, TimeZone, Timelike, Utc};
use serde_json::{Value, json};
use tokio::time::{MissedTickBehavior, interval};

use crate::memory_workers::{self, Skip};
use crate::parts::PartSettings as _;
use crate::semantic::KnowledgeState;
use crate::semantic::knowledge_state::KnowledgeFuture;
use crate::store::persistence::search_grades::UngradedEvent;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_state::{DueReason, Refusal, due_window_once};
use candidates::candidates_phase;
use grade::{Graded, grade_event};
use part::TICK_INTERVAL;
use search_decide::{NoAnswer, SearchJev};
use tune::{Tuned, tune_if_due};

const GRADE_BATCH: i64 = 200;
const SEARCH_CALLS_PER_PASS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tick {
    TuningOff,
    OutsideWindow,
    Busy,
    NotAdmitted(Refusal),
    Ran(Pass),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pass {
    pub graded: usize,
    pub unanswered: usize,
    pub thread_candidates: usize,
    pub lesson_pairs: usize,
    pub stopped: Option<Stop>,
    pub tuned: Option<Tuned>,
}

impl Pass {
    pub fn counts(&self) -> Value {
        json!({
            "graded": self.graded,
            "unanswered": self.unanswered,
            "tuned": self.tuned.map(|tuned| format!("{tuned:?}")),
            "thread_candidates": self.thread_candidates,
            "lesson_pairs": self.lesson_pairs,
            "stopped": self.stopped.map(|stop| format!("{stop:?}")),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    MachineBusy,
    RerankerFailed,
    DatabaseFailed,
    MoreToGrade,
}

pub fn spawn_rerank_nightly(state: &KnowledgeState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("rerank_nightly: no persistence — not spawning");
        return;
    };
    let state = state.clone();
    let shutdown = state.shutdown();
    let tracker = state.tracker();
    tracker.spawn(async move {
        let records = Records::open(Some(&persist)).await;
        let mut ticker = interval(TICK_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    run_tick(&state, &persist, &records, Utc::now()).await;
                }
            }
        }
    });
    tracing::info!(
        interval_secs = TICK_INTERVAL.as_secs(),
        "rerank_nightly: worker spawned"
    );
}

pub async fn run_tick(
    state: &KnowledgeState,
    persist: &PersistHandle,
    records: &Records,
    now: DateTime<Utc>,
) -> Tick {
    let tick = gated_tick(state, persist, records, now).await;
    match skip_of(&tick) {
        Err(reason) => records.skipped(reason, now, &quiet_budget(state)),
        Ok(_) => records.pairs_between_runs(now, &quiet_budget(state)),
    }
    tick
}

pub fn skip_of(tick: &Tick) -> Result<&Pass, Skip> {
    match tick {
        Tick::Ran(pass) => Ok(pass),
        Tick::TuningOff => Err(Skip::Off),
        Tick::OutsideWindow => Err(Skip::OutsideWindow),
        Tick::Busy => Err(Skip::Busy),
        Tick::NotAdmitted(refusal) => Err(Skip::Worker(refusal.clone())),
    }
}

async fn gated_tick(
    state: &KnowledgeState,
    persist: &PersistHandle,
    records: &Records,
    now: DateTime<Utc>,
) -> Tick {
    let budget = quiet_budget(state);
    if !budget.tuning_enabled {
        return Tick::TuningOff;
    }
    let idle = LoadIdle { state };
    let in_window = budget.in_window(now.hour());
    let last_finished = records.main.last_finished();
    match memory_workers::gate(in_window, last_finished, now, idle.is_idle().await) {
        Some(Skip::OutsideWindow) => return Tick::OutsideWindow,
        Some(_) => return Tick::Busy,
        None => {}
    }
    if let Err(refusal) = persist.worker_role_admission(&ROLE, TICK_INTERVAL).await {
        return Tick::NotAdmitted(refusal);
    }
    records.main.started();
    let due = if in_window {
        DueReason::WindowPass
    } else {
        DueReason::CatchUp
    };
    let window = window_start(now, budget.start_hour_utc);
    let with_pairs = due_window_once(window, records.pairs.last_window_start()).is_some();
    if with_pairs {
        records.pairs.started();
    }
    let pass = pass_with(state, persist, &budget, now, &idle, with_pairs).await;
    records.finished(&pass, due, window, with_pairs).await;
    report(&pass);
    Tick::Ran(pass)
}

pub async fn night_pass(
    state: &KnowledgeState,
    persist: &PersistHandle,
    budget: &NightSettings,
    now: DateTime<Utc>,
    idle: &(impl Idle + Sync),
) -> Pass {
    pass_with(state, persist, budget, now, idle, true).await
}

async fn pass_with(
    state: &KnowledgeState,
    persist: &PersistHandle,
    budget: &NightSettings,
    now: DateTime<Utc>,
    idle: &(impl Idle + Sync),
    with_pairs: bool,
) -> Pass {
    let mut pass = Pass::default();
    let template = &budget.grading_prompt;
    pass.stopped = grade_phase(state, persist, idle, template, &mut pass).await;
    let window_start = window_start(now, budget.start_hour_utc);
    if pass.stopped.is_none() {
        pass.stopped = tune_phase(state, persist, window_start, now, &mut pass.tuned).await;
    }
    if pass.stopped.is_none() {
        pass.stopped = candidates_phase(
            state,
            persist,
            idle,
            window_start,
            &mut pass.thread_candidates,
        )
        .await;
    }
    if with_pairs
        && pass.stopped.is_none()
        && let Some(phase) = state.lesson_pairs.clone()
    {
        pass.stopped = phase
            .run(state, persist, idle, &mut pass.lesson_pairs)
            .await;
    }
    pass
}

async fn tune_phase(
    state: &KnowledgeState,
    persist: &PersistHandle,
    window_start: DateTime<Utc>,
    now: DateTime<Utc>,
    tuned: &mut Option<Tuned>,
) -> Option<Stop> {
    match tune_if_due(state, persist, window_start, now).await {
        Ok(done) => {
            *tuned = Some(done);
            None
        }
        Err(error) => Some(database_failed(&error, "tuning")),
    }
}

pub fn database_failed(error: &dyn std::fmt::Display, step: &'static str) -> Stop {
    tracing::warn!(%error, step, "rerank_nightly: a database step failed");
    Stop::DatabaseFailed
}

async fn grade_phase(
    state: &KnowledgeState,
    persist: &PersistHandle,
    idle: &impl Idle,
    template: &str,
    pass: &mut Pass,
) -> Option<Stop> {
    let jev = SearchJev::open(state.decision_env().as_ref(), SEARCH_CALLS_PER_PASS).await;
    let events = match events_to_grade(persist, jev.as_ref()).await {
        Ok(events) => events,
        Err(error) => {
            tracing::warn!(%error, "rerank_nightly: could not list ungraded searches");
            return Some(Stop::DatabaseFailed);
        }
    };
    let batch_was_full = i64::try_from(events.len()).is_ok_and(|n| n >= GRADE_BATCH);
    let grader = Grader {
        state,
        persist,
        jev,
        template,
    };
    match grade_events(&grader, events, idle, pass).await {
        Ok(()) if batch_was_full && pass.graded > 0 => Some(Stop::MoreToGrade),
        Ok(()) | Err(Cut::NoAnswers) => None,
        Err(Cut::Pass(stop)) => Some(stop),
    }
}

async fn events_to_grade(
    persist: &PersistHandle,
    jev: Option<&SearchJev>,
) -> Result<Vec<UngradedEvent>, PersistError> {
    let limit = jev.map_or(GRADE_BATCH, |jev| jev.unanswered.room_for(GRADE_BATCH));
    let events = persist
        .knowledge()
        .ungraded_search_events(limit, grade::GRADER)
        .await?;
    Ok(match jev {
        Some(jev) => jev
            .unanswered
            .asked_last(events, |event| event.event_id, GRADE_BATCH),
        None => events,
    })
}

struct Grader<'a> {
    state: &'a KnowledgeState,
    persist: &'a PersistHandle,
    jev: Option<SearchJev>,
    template: &'a str,
}

enum Cut {
    Pass(Stop),
    NoAnswers,
}

async fn grade_events(
    grader: &Grader<'_>,
    events: Vec<UngradedEvent>,
    idle: &impl Idle,
    pass: &mut Pass,
) -> Result<(), Cut> {
    let (state, persist) = (grader.state, grader.persist);
    for event in events {
        if !idle.is_idle().await {
            return Err(Cut::Pass(Stop::MachineBusy));
        }
        match grade_event(state, persist, &event, grader.jev.as_ref(), grader.template).await {
            Ok(Graded::Recorded) => pass.graded += 1,
            Ok(Graded::LeftOpen(no_answer)) => {
                pass.unanswered += 1;
                if no_answer == NoAnswer::AnySearch {
                    return Err(Cut::NoAnswers);
                }
            }
            Ok(Graded::RerankerFailed) => return Err(Cut::Pass(Stop::RerankerFailed)),
            Err(error) => {
                tracing::warn!(%error, event = event.event_id, "rerank_nightly: grading failed");
                return Err(Cut::Pass(Stop::DatabaseFailed));
            }
        }
    }
    Ok(())
}

pub trait Idle {
    fn is_idle(&self) -> impl Future<Output = bool> + Send;
}

pub trait IdleCheck: Sync {
    fn idle_now(&self) -> KnowledgeFuture<'_, bool>;
}

impl<T: Idle + Sync> IdleCheck for T {
    fn idle_now(&self) -> KnowledgeFuture<'_, bool> {
        Box::pin(self.is_idle())
    }
}

pub trait PairsPhase: Send + Sync {
    fn run<'a>(
        &'a self,
        state: &'a KnowledgeState,
        persist: &'a PersistHandle,
        idle: &'a dyn IdleCheck,
        found: &'a mut usize,
    ) -> KnowledgeFuture<'a, Option<Stop>>;
}

struct LoadIdle<'a> {
    state: &'a KnowledgeState,
}

impl Idle for LoadIdle<'_> {
    async fn is_idle(&self) -> bool {
        let ceiling = quiet_budget(self.state).max_load_per_cpu;
        load::under_ceiling(load::load_per_cpu(), ceiling)
    }
}

pub fn quiet_budget(state: &KnowledgeState) -> NightSettings {
    NightSettings::in_force(&state.in_force)
}

pub fn window_start(now: DateTime<Utc>, start_hour: u32) -> DateTime<Utc> {
    let today = now.date_naive().and_hms_opt(start_hour, 0, 0);
    let start = today.map(|t| Utc.from_utc_datetime(&t)).unwrap_or(now);
    if start > now {
        start - chrono::Duration::days(1)
    } else {
        start
    }
}

fn report(pass: &Pass) {
    if pass.graded == 0
        && pass.unanswered == 0
        && pass.tuned.is_none()
        && pass.thread_candidates == 0
        && pass.lesson_pairs == 0
    {
        return;
    }
    tracing::info!(
        graded = pass.graded,
        unanswered = pass.unanswered,
        thread_candidates = pass.thread_candidates,
        lesson_pairs = pass.lesson_pairs,
        stopped = ?pass.stopped,
        tuned = ?pass.tuned,
        "rerank_nightly: pass finished"
    );
}
