use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;
use tokio::sync::{Notify, RwLock};
use tokio_util::sync::CancellationToken;

use crate::analysis::AnalyzerRegistry;
use crate::compose_prompt::ComposerService;
use crate::config::live::LiveConfig;
use crate::decision_labels::LabelSettings;
use crate::filter::service::FilterService;
use crate::in_flight::InFlightRegistry;
use crate::lesson_worker::relevance::{check_history, reload_selection};
use crate::llm::decisions::learning::served;
use crate::parts::PartSettings as _;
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
    let mut is_done = true;
    loop {
        if !next_reload(&signal, &shutdown, is_done).await {
            return;
        }
        tokio::select! {
            biased;
            _ = shutdown.cancelled() => return,
            _ = tokio::time::sleep(COALESCE_WINDOW) => {}
        }
        is_done = reload_once(&targets).await;
    }
}

async fn reload_once(targets: &ReloadTargets) -> bool {
    reload_in_force(targets).await;
    reload_steerers(targets.steerers.as_deref()).await;
    reload_filters(targets.filters.as_deref()).await;
    apply_live_config(targets).await;
    let models_are_checked = reload_fitted_models(targets).await;
    log_reloaded();
    models_are_checked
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

async fn reload_fitted_models(targets: &ReloadTargets) -> bool {
    let Some(persist) = &targets.persist else {
        return true;
    };
    let fits = LabelSettings::in_force(&targets.in_force).fitted_models;
    let relevance = targets.lesson_cache.load().relevance.clone();
    check_history(&relevance, persist).await;
    reload_selection(&relevance, persist, fits).await;
    let done = if fits {
        served::reload(persist).await.map(|_| ())
    } else {
        served::stop(persist).await
    };
    done.inspect_err(|error| {
        tracing::warn!(%error, "db_listener: the fitted decision models are out until they can be checked again");
    })
    .is_ok()
}

async fn next_reload(signal: &Notify, shutdown: &CancellationToken, is_done: bool) -> bool {
    loop {
        tokio::select! {
            biased;
            _ = shutdown.cancelled() => return false,
            _ = signal.notified() => return true,
            _ = tokio::time::sleep(BACKSTOP_WHILE_DISCONNECTED) => {
                if !is_done || !crate::mike_state::listener::is_connected() {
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
