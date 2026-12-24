use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::session_jobs::{self, Actor};
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use sweep::SweepContext;

pub mod label_tick;
pub mod sweep;
pub mod targets;

pub const SWEEP_INTERVAL: Duration = Duration::from_secs(60);

pub fn spawn_quiescence_worker(state: &AppState) {
    let Some(persist) = state.persist.clone() else {
        log_not_spawning_no_persistence();
        return;
    };

    for actor in [Actor::Reply, Actor::Proposal] {
        session_jobs::spawn(state, actor, move |state, _job| {
            label_tick::process(state, actor)
        });
    }
    let live_config = state.live_config.clone();
    let settings = state.in_force.clone();
    let key_slot = state.steerer_openrouter_key.clone();
    let toggles = state.in_force.clone();
    let shutdown = state.shutdown();
    let usage_sink = state.llm_usage_sink.clone();
    let embedding = state.embedding_service.clone();
    let lessons = state.lesson_hooks.clone();

    state.tracker.spawn(async move {
        run(RunArgs {
            persist,
            key_slot,
            toggles,
            live_config,
            settings,
            shutdown,
            usage_sink,
            embedding,
            lessons,
        })
        .await;
    });

    tracing::info!("quiescence_worker: spawned");
}

fn log_not_spawning_no_persistence() {
    tracing::debug!("quiescence_worker: no persistence — not spawning");
}

struct RunArgs {
    persist: PersistHandle,
    key_slot: crate::llm::key::OpenRouterKeySlot,
    toggles: crate::mike_state::InForce,
    live_config: Arc<crate::config::live::LiveConfig>,
    settings: crate::mike_state::InForce,
    shutdown: CancellationToken,
    usage_sink: Option<Arc<dyn crate::llm::LlmUsageSink>>,
    embedding: crate::analysis::embeddings::EmbeddingService,
    lessons: crate::state::lesson_hooks::LessonHookCell,
}

async fn run(args: RunArgs) {
    let RunArgs {
        persist,
        key_slot,
        toggles,
        live_config,
        settings,
        shutdown,
        usage_sink,
        embedding,
        lessons,
    } = args;

    let mut interval = tokio::time::interval(SWEEP_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let mut tick: u64 = 0;
    loop {
        tokio::select! {
            biased;

            _ = shutdown.cancelled() => {
                log_shutdown_signalled();
                return;
            }

            _ = interval.tick() => {
                tick += 1;
                let steerer_config = live_config.load().steerer.clone();
                let ctx = SweepContext {
                    persist: &persist,
                    key_slot: &key_slot,
                    config: &steerer_config,
                    settings: &settings,
                    usage_sink: usage_sink.as_ref(),
                    embedding: &embedding,
                    lessons: crate::state::lesson_hooks::hooks_in(&lessons),
                    toggles: &toggles,
                };
                ctx.lessons
                    .proposer_tick(&ctx, tick, toggles.toggles().judge_lessons)
                    .await;
            }
        }
    }
}

pub(crate) fn quiet_secs_of(config: &crate::config::steerer::SteererConfig) -> i64 {
    i64::try_from(config.quiescence_minutes.saturating_mul(60)).unwrap_or(i64::MAX)
}

fn log_shutdown_signalled() {
    tracing::debug!("quiescence_worker: shutdown signalled, exiting");
}
