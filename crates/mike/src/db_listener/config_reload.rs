use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;
use tokio::sync::{Notify, RwLock};
use tokio_util::sync::CancellationToken;

use crate::analysis::AnalyzerRegistry;
use crate::compose_prompt::ComposerService;
use crate::config::live::LiveConfig;
use crate::filter::service::FilterService;
use crate::in_flight::InFlightRegistry;
use crate::lesson_worker::relevance::{check_history, refresh_shares};
use crate::state::AppState;
use crate::steerer::service::SteeringService;
use crate::store::RequestStore;
use crate::store::persistence::PersistHandle;

pub const CONFIG_CHANNEL: &str = "mike.config_changed";

const COALESCE_WINDOW: Duration = Duration::from_millis(250);

pub const BACKSTOP_WHILE_DISCONNECTED: Duration = Duration::from_secs(30);

#[derive(Clone, Default)]
pub struct ConfigReloader {
    signal: Arc<Notify>,
}

impl ConfigReloader {
    pub fn request(&self) {
        self.signal.notify_one();
    }
}

struct ReloadTargets {
    in_force: crate::mike_state::InForce,
    live_config: Arc<LiveConfig>,
    in_flight: Arc<InFlightRegistry>,
    store: Arc<RwLock<RequestStore>>,
    analyzer_registry: Arc<ArcSwap<AnalyzerRegistry>>,
    composer: Arc<ComposerService>,
    persist: Option<PersistHandle>,
    steerers: Option<Arc<SteeringService>>,
    filters: Option<Arc<FilterService>>,
    lesson_cache: crate::lesson_cache::LessonCache,
}

pub fn spawn_config_reloader(state: &AppState) -> ConfigReloader {
    let reloader = ConfigReloader::default();
    let targets = ReloadTargets {
        in_force: state.in_force.clone(),
        live_config: state.live_config.clone(),
        in_flight: state.in_flight.clone(),
        store: state.store.clone(),
        analyzer_registry: state.analyzer_registry.clone(),
        composer: state.composer.clone(),
        persist: state.persist.clone(),
        steerers: state.steerer_service().cloned(),
        filters: state.filter_service().cloned(),
        lesson_cache: state.lesson_cache.clone(),
    };
    let signal = reloader.signal.clone();
    let shutdown = state.shutdown.clone();
    state.tracker.spawn(reload_loop(signal, targets, shutdown));
    reloader
}

async fn reload_loop(signal: Arc<Notify>, targets: ReloadTargets, shutdown: CancellationToken) {
    loop {
        if !next_reload(&signal, &shutdown).await {
            return;
        }
        tokio::select! {
            biased;
            _ = shutdown.cancelled() => return,
            _ = tokio::time::sleep(COALESCE_WINDOW) => {}
        }
        reload_once(&targets).await;
    }
}

async fn reload_once(targets: &ReloadTargets) {
    reload_in_force(targets).await;
    reload_steerers(targets.steerers.as_deref()).await;
    reload_filters(targets.filters.as_deref()).await;
    apply_live_config(targets).await;
    reload_lesson_choice(targets).await;
    log_reloaded();
}

async fn reload_steerers(steerers: Option<&SteeringService>) {
    let Some(steerers) = steerers else {
        return;
    };
    if let Err(error) = steerers.reload_from_db().await {
        tracing::warn!(%error, "db_listener: steerer registry reload failed");
    }
}

async fn reload_filters(filters: Option<&FilterService>) {
    let Some(filters) = filters else {
        return;
    };
    if let Err(error) = filters.reload_from_db().await {
        tracing::warn!(%error, "db_listener: filter rules reload failed");
    }
}

async fn reload_in_force(targets: &ReloadTargets) {
    let Some(persist) = &targets.persist else {
        return;
    };
    let reloaded = targets
        .in_force
        .reload(persist, crate::mike_state::ReloadCause::Reload)
        .await;
    if let Err(error) = reloaded {
        tracing::warn!(%error, "db_listener: settings in force reload failed");
    }
}

async fn reload_lesson_choice(targets: &ReloadTargets) {
    let Some(persist) = &targets.persist else {
        return;
    };
    let relevance = targets.lesson_cache.load().relevance.clone();
    check_history(&relevance, persist).await;
    refresh_shares(&relevance, persist).await;
}

async fn next_reload(signal: &Notify, shutdown: &CancellationToken) -> bool {
    loop {
        tokio::select! {
            biased;
            _ = shutdown.cancelled() => return false,
            _ = signal.notified() => return true,
            _ = tokio::time::sleep(BACKSTOP_WHILE_DISCONNECTED) => {
                if !crate::mike_state::listener::is_connected() {
                    return true;
                }
            }
        }
    }
}

fn log_reloaded() {
    tracing::debug!("db_listener: feature toggles and settings reloaded from the database");
}

async fn apply_live_config(targets: &ReloadTargets) {
    let config = targets.live_config.load();
    targets
        .in_flight
        .set_max(usize::try_from(config.max_in_flight).unwrap_or(usize::MAX));
    targets
        .store
        .write()
        .await
        .set_max_store_bytes(config.max_store_bytes);
    rebuild_analyzers(&targets.analyzer_registry, &config);
    crate::state::construction_pipeline::apply_composition_enabled(
        &targets.composer,
        targets.persist.as_ref(),
        config.composition_enabled,
    )
    .await;
    crate::serve::tracing_init::set_log_level(&config.log_level);
}

fn rebuild_analyzers(registry: &ArcSwap<AnalyzerRegistry>, config: &crate::config::ProxyConfig) {
    match AnalyzerRegistry::with_defaults(&config.analysis) {
        Ok(rebuilt) => registry.store(Arc::new(rebuilt)),
        Err(error) => tracing::warn!(%error, "db_listener: analyzer registry rebuild failed"),
    }
}
