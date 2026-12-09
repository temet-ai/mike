use crate::store::persistence::lessons_repo::LessonsPersist as _;
pub mod action_record;
pub mod gc;
pub mod nightly;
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
mod snapshot_db_tests;
#[cfg(test)]
pub mod snapshot_tests;

use std::sync::Arc;
use std::time::Instant;

use chrono::{DateTime, Local, TimeZone, Timelike, Utc};
use tokio_util::sync::CancellationToken;

use crate::analysis::EmbeddingService;
use crate::circuit_breaker::CircuitBreaker;
use crate::lessons_settings::LessonWorkerConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerRecord, WorkerSpec};

pub use crate::lesson_cache::{InjectableLesson, LessonCache, LessonRoute, LessonSnapshot};

/// Consecutive failed session-consolidation ticks before the breaker
/// trips and skips embed_documents calls entirely for a cooldown window.
const CIRCUIT_BREAKER_THRESHOLD: u32 = 3;

/// Initial breaker cooldown once tripped; doubles on repeated probe
/// failure up to [`CIRCUIT_BREAKER_COOLDOWN_MAX_SECS`].
const CIRCUIT_BREAKER_COOLDOWN_BASE_SECS: u64 = 300;

/// Ceiling on the breaker cooldown.
const CIRCUIT_BREAKER_COOLDOWN_MAX_SECS: u64 = 3600;

/// Session consolidation poll interval — check for idle raw lessons
/// every 30 seconds regardless of `session_consolidation_idle_secs`.
/// The idle threshold itself is applied in the discovery SQL (`created_at < $1`).
const SESSION_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);

pub const WORKER: WorkerSpec =
    WorkerSpec::new("lesson_worker", Cadence::Every(SESSION_POLL_INTERVAL));

pub fn spawn_lesson_worker(state: &AppState) {
    let Some(persist) = state.persist.clone() else {
        tracing::debug!("lesson_worker: persistence not wired — skipping spawn");
        return;
    };

    let embedding = state.embedding_service();
    let shutdown = state.shutdown();
    let live_config = state.live_config.clone();
    let cache = state.lesson_cache.clone();
    let toggles = state.in_force.clone();

    state.tracker.spawn(async move {
        run(persist, embedding, shutdown, live_config, cache, toggles).await;
    });
}

fn live_worker_config(live_config: &crate::config::live::LiveConfig) -> LessonWorkerConfig {
    live_config.load().sections.get::<LessonWorkerConfig>()
}

fn gc_interval_of(config: &LessonWorkerConfig) -> std::time::Duration {
    std::time::Duration::from_secs(config.gc_interval_secs.max(1))
}

/// UTC instant for local midnight on `now`'s calendar date. The DB-backed
/// "did the nightly already run today" check needs a fixed instant, not a
/// local calendar day, so the app's timezone and the DB server's can never
/// silently disagree. `.earliest()` picks the first occurrence on a
/// DST-ambiguous local midnight; only a nonexistent local time (a
/// spring-forward gap exactly at midnight) yields `None`, and callers treat
/// that as "skip this check, try again next tick".
fn local_midnight_utc(now: DateTime<Local>) -> Option<DateTime<Utc>> {
    let naive_midnight = now.date_naive().and_hms_opt(0, 0, 0)?;
    Local
        .from_local_datetime(&naive_midnight)
        .earliest()
        .map(|dt| dt.with_timezone(&Utc))
}

/// Dependencies for one scheduled tick, stable across every tick of
/// [`run`]'s loop. Bundled to keep [`run_scheduled_tick`]'s signature
/// small — mirrors `judge_worker::session_poll::SessionPollDeps`'s role
/// for the sibling session-judge worker.
struct TickCtx<'a> {
    persist: &'a PersistHandle,
    embedding: &'a EmbeddingService,
    cache: &'a LessonCache,
    config: &'a LessonWorkerConfig,
}

async fn run(
    persist: PersistHandle,
    embedding: EmbeddingService,
    shutdown: CancellationToken,
    live_config: Arc<crate::config::live::LiveConfig>,
    cache: LessonCache,
    toggles: crate::mike_state::InForce,
) {
    tracing::info!("lesson_worker: starting");
    let record = crate::worker_state::record(Some(&persist), WORKER).await;

    refresh::refresh_lesson_cache_inner(&persist, &cache).await;
    let mut loop_state = LoopState {
        holdings_restored: restore_holdings(&persist, &cache, false).await,
        startup_pending: true,
        last_gc: Instant::now()
            .checked_sub(gc_interval_of(&live_worker_config(&live_config)))
            .unwrap_or_else(Instant::now),
        embed_breaker: vector_repair::EmbeddingWork::new(),
    };
    log_embedding_state_at_startup(&embedding);

    let mut session_interval = tokio::time::interval(SESSION_POLL_INTERVAL);
    session_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        if let Wake::Shutdown = next_wake(&shutdown, &mut session_interval).await {
            log_shutdown_signalled();
            return;
        }
        let ctx = TickCtx {
            persist: &persist,
            embedding: &embedding,
            cache: &cache,
            config: &live_worker_config(&live_config),
        };
        session_tick(&ctx, &toggles, &mut loop_state, &record).await;
    }
}

enum Wake {
    Shutdown,
    Tick,
}

async fn next_wake(shutdown: &CancellationToken, interval: &mut tokio::time::Interval) -> Wake {
    tokio::select! {
        biased;
        _ = shutdown.cancelled() => Wake::Shutdown,
        _ = interval.tick() => Wake::Tick,
    }
}

struct LoopState {
    holdings_restored: bool,
    startup_pending: bool,
    last_gc: Instant,
    embed_breaker: vector_repair::EmbeddingWork,
}

async fn session_tick(
    ctx: &TickCtx<'_>,
    toggles: &crate::mike_state::InForce,
    state: &mut LoopState,
    record: &WorkerRecord,
) {
    state.holdings_restored =
        restore_holdings(ctx.persist, ctx.cache, state.holdings_restored).await;
    run_startup_catchup_once(ctx.persist, ctx.config, toggles, &mut state.startup_pending).await;
    run_enabled_tick(
        ctx,
        toggles,
        gc_interval_of(ctx.config),
        &mut state.last_gc,
        &mut state.embed_breaker,
        record,
    )
    .await;
}

async fn restore_holdings(persist: &PersistHandle, cache: &LessonCache, done: bool) -> bool {
    if done {
        return true;
    }
    let snapshot = cache.load_full();
    crate::lesson_delivery::holdings::restore(persist, &snapshot.relevance).await
}

async fn run_startup_catchup_once(
    persist: &PersistHandle,
    config: &LessonWorkerConfig,
    toggles: &crate::mike_state::InForce,
    pending: &mut bool,
) {
    if *pending && toggles.toggles().lesson_worker {
        *pending = false;
        run_startup_nightly_catchup(persist, config).await;
    }
}

async fn run_enabled_tick(
    ctx: &TickCtx<'_>,
    toggles: &crate::mike_state::InForce,
    gc_interval_duration: std::time::Duration,
    last_gc: &mut Instant,
    embed_breaker: &mut vector_repair::EmbeddingWork,
    record: &WorkerRecord,
) {
    if !toggles.toggles().lesson_worker {
        log_disabled_via_toggle();
        record.skipped(Skip::ToggleOff);
        return;
    }
    record.started();
    run_scheduled_tick(ctx, gc_interval_duration, last_gc, embed_breaker).await;
    record
        .ran(Ran::scheduled(false, DueReason::Scheduled))
        .await;
}

/// Logged when shutdown fires between ticks — see [`run`].
fn log_shutdown_signalled() {
    tracing::debug!("lesson_worker: shutdown signalled, exiting");
}

fn log_disabled_via_toggle() {
    tracing::debug!("lesson_worker: disabled via feature toggle — paused until enabled");
}

/// Logged once at startup — see [`run`].
fn log_embedding_state_at_startup(embedding: &EmbeddingService) {
    if !embedding.is_available() {
        log_embedding_disabled_at_startup();
    }
}

/// Logged when the embedding service starts disabled — see
/// [`log_embedding_state_at_startup`].
fn log_embedding_disabled_at_startup() {
    tracing::info!(
        "lesson_worker: embedding service disabled at startup — raw-lesson consolidation paused; GC and lesson-cache refresh still run"
    );
}

/// True when `now`'s local hour is at/after `nightly_hour` — the startup
/// catch-up test: has today's nightly window already passed.
fn is_at_or_after_nightly_hour(now: DateTime<Local>, nightly_hour: u8) -> bool {
    now.hour() >= u32::from(nightly_hour)
}

/// True when `now`'s local hour exactly matches `nightly_hour` — the
/// per-tick scheduled-window test (only touches the DB once per hour).
fn is_nightly_hour(now: DateTime<Local>, nightly_hour: u8) -> bool {
    now.hour() == u32::from(nightly_hour)
}

/// Run nightly consolidation now if it has not already run since local
/// midnight on `now`'s date. Shared by the startup catch-up and the
/// per-tick scheduled check — only `trigger` (recorded on the
/// consolidation run) differs between them.
async fn run_nightly_if_due(
    persist: &PersistHandle,
    now: DateTime<Local>,
    max_lessons_per_project: i64,
    trigger: &str,
) {
    let Some(since) = local_midnight_utc(now) else {
        log_local_midnight_unresolved(trigger);
        return;
    };
    match persist.lessons().nightly_ran_since(since).await {
        Ok(false) => {
            nightly::run_nightly_consolidation(persist, max_lessons_per_project, trigger).await;
        }
        Ok(true) => {}
        Err(e) => log_nightly_ran_check_failed(trigger, &e),
    }
}

/// Logged when today's local midnight cannot be resolved — see
/// [`run_nightly_if_due`].
fn log_local_midnight_unresolved(trigger: &str) {
    tracing::warn!(trigger, "lesson_worker: could not resolve local midnight");
}

/// Logged when checking whether the nightly pass already ran fails — see
/// [`run_nightly_if_due`].
fn log_nightly_ran_check_failed(trigger: &str, e: &crate::store::persistence::PersistError) {
    tracing::warn!(
        error = %e,
        trigger,
        "lesson_worker: failed to check nightly-ran state"
    );
}

/// Startup catch-up: if today's nightly hour has already passed with no
/// successful run recorded, run one now instead of silently waiting for
/// tomorrow's window — see [`run`].
async fn run_startup_nightly_catchup(persist: &PersistHandle, config: &LessonWorkerConfig) {
    let now = Local::now();
    if is_at_or_after_nightly_hour(now, config.nightly_consolidation_hour) {
        run_nightly_if_due(
            persist,
            now,
            config.max_lessons_per_project,
            "startup_catchup",
        )
        .await;
    }
}

/// Per-tick nightly check: only touches the DB when the hour actually
/// matches — the ran-today gate is one EXISTS lookup, not a per-tick cost.
async fn maybe_run_nightly(persist: &PersistHandle, config: &LessonWorkerConfig) {
    let now = Local::now();
    if is_nightly_hour(now, config.nightly_consolidation_hour) {
        run_nightly_if_due(persist, now, config.max_lessons_per_project, "schedule").await;
    }
}

/// Per-tick GC check.
async fn maybe_run_gc(
    persist: &PersistHandle,
    gc_interval_duration: std::time::Duration,
    last_gc: &mut Instant,
) {
    if last_gc.elapsed() >= gc_interval_duration {
        gc::run_gc(persist).await;
        *last_gc = Instant::now();
    }
}

async fn maybe_run_session_consolidation(ctx: &TickCtx<'_>, embed_breaker: &mut CircuitBreaker) {
    if !ctx.embedding.is_available() {
        return;
    }
    let breaker_now = Instant::now();
    if embed_breaker.should_skip(breaker_now) {
        log_breaker_open();
        return;
    }
    if embed_breaker.is_probing(breaker_now) {
        log_breaker_probing();
    }
    let embed_call_failed = session_consolidation::run_session_consolidation(
        ctx.persist,
        ctx.embedding,
        ctx.config.session_consolidation_idle_secs,
        ctx.config.dedup_threshold,
    )
    .await;
    embed_breaker.record(!embed_call_failed, Instant::now());
}

fn log_breaker_open() {
    tracing::debug!("lesson_worker: circuit breaker open — skipping session consolidation");
}

fn log_breaker_probing() {
    tracing::info!("lesson_worker: circuit breaker probing recovery");
}

async fn run_scheduled_tick(
    ctx: &TickCtx<'_>,
    gc_interval_duration: std::time::Duration,
    last_gc: &mut Instant,
    embed_breaker: &mut vector_repair::EmbeddingWork,
) {
    maybe_run_nightly(ctx.persist, ctx.config).await;
    maybe_run_gc(ctx.persist, gc_interval_duration, last_gc).await;
    embed_breaker.repair(ctx.persist, ctx.embedding).await;
    maybe_run_session_consolidation(ctx, &mut embed_breaker.consolidation).await;

    refresh::refresh_lesson_cache_inner(ctx.persist, ctx.cache).await;
    let snapshot = ctx.cache.load_full();
    relevance::refresh(&snapshot.relevance, ctx.embedding, ctx.persist, &snapshot).await;
}

pub async fn refresh_lesson_cache(state: &AppState) {
    let Some(persist) = state.persist.as_ref() else {
        return;
    };
    refresh::refresh_lesson_cache_inner(persist, &state.lesson_cache).await;
}

pub async fn consolidate_once(state: &AppState) {
    let Some(persist) = state.persist.as_ref() else {
        return;
    };
    let worker_config = live_worker_config(&state.live_config);
    session_consolidation::run_session_consolidation(
        persist,
        &state.embedding_service(),
        worker_config.session_consolidation_idle_secs,
        worker_config.dedup_threshold,
    )
    .await;
}

pub async fn nightly_once(state: &AppState) {
    let Some(persist) = state.persist.as_ref() else {
        return;
    };
    nightly::run_nightly_consolidation(
        persist,
        live_worker_config(&state.live_config).max_lessons_per_project,
        "manual",
    )
    .await;
}

pub async fn gc_once(state: &AppState) {
    let Some(persist) = state.persist.as_ref() else {
        return;
    };
    gc::run_gc(persist).await;
}
