use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64};

use arc_swap::ArcSwap;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::analysis::AnalyzerRegistry;
use crate::filter::FilterConfig;
use crate::store::RequestStore;
use crate::store::persistence::PersistHandle;

use super::construction_llm as llm_wiring;
use super::construction_pipeline as pipeline;
use super::construction_services as services;
use super::{AppState, BaseState};
use crate::config::ProxyConfig;

impl AppState {
    pub async fn new(config: ProxyConfig) -> anyhow::Result<Self> {
        let registry = AnalyzerRegistry::with_defaults(&config.analysis)?;
        Self::new_with_registry(config, registry).await
    }

    pub async fn new_with_shutdown(
        config: ProxyConfig,
        shutdown: CancellationToken,
    ) -> anyhow::Result<Self> {
        let registry = AnalyzerRegistry::with_defaults(&config.analysis)?;
        Self::new_with_registry_and_shutdown(config, registry, shutdown).await
    }

    pub async fn new_with_registry(
        config: ProxyConfig,
        analyzer_registry: AnalyzerRegistry,
    ) -> anyhow::Result<Self> {
        Self::new_with_registry_and_shutdown(config, analyzer_registry, CancellationToken::new())
            .await
    }

    async fn new_with_registry_and_shutdown(
        config: ProxyConfig,
        analyzer_registry: AnalyzerRegistry,
        shutdown: CancellationToken,
    ) -> anyhow::Result<Self> {
        crate::features_settings::register();
        let mut config = config;
        let retention = pipeline::build_retention_policy(&config);
        let client = pipeline::build_http_client()?;
        let (event_tx, _) = tokio::sync::broadcast::channel(256);
        let mut store = RequestStore::new(retention.clone());
        let analyzer_registry = Arc::new(ArcSwap::from_pointee(analyzer_registry));
        store.set_analysis(analyzer_registry.clone(), event_tx.clone());
        let metrics_handle = pipeline::install_metrics(retention.max_store_bytes)?;
        let persist = services::seed_persistence(&config).await?;
        let tracker = TaskTracker::new();
        let llm_usage_sink = services::seed_llm_usage_sink(persist.as_ref(), &tracker).await;
        let live_config = services::fold_into_live_config(persist.as_ref(), &mut config).await;
        services::attach_persist_to_store(&mut store, persist.as_ref());
        let steerer_openrouter_key = llm_wiring::seed_openrouter_key_slot(&config);
        let embedding_service = pipeline::wire_embedding_service(&mut store, &config.embedding);
        let rerank_service = crate::analysis::RerankService::new(&config.rerank);
        let in_force = crate::mike_state::InForce::from_config(&config);
        crate::llm::provider::install(in_force.clone());
        if let Some(handle) = persist.as_ref() {
            handle.attach_in_force(&in_force);
        }
        warn_retired_correction(&config);
        let judge_llm = llm_wiring::build_judge_llm(&config.steerer, llm_usage_sink.as_ref());
        let filter_config = Arc::new(ArcSwap::from_pointee(FilterConfig::default()));
        let filter_service =
            services::seed_filter_service(persist.as_ref(), &filter_config).await?;
        let (steerer_registry, steerer_service, settings_service) =
            services::seed_config(persist.as_ref(), &in_force, &config).await;
        services::attach_live_config(settings_service.as_ref(), &live_config);
        let feature_toggle_service =
            services::seed_feature_toggle_service(persist.as_ref(), &in_force).await;
        let composer = pipeline::seed_composer(&config, persist.as_ref()).await;
        let in_flight = pipeline::build_in_flight_registry(config.max_in_flight);
        let store_arc = Arc::new(RwLock::new(store));
        let shed_registry = pipeline::build_shed_registry(&store_arc);
        let model_catalogue = pipeline::build_model_catalogue(&client, &config.steerer);
        let (base, remote_control_streams, injection_gate) = Wired {
            store: store_arc,
            client,
            event_tx,
            config,
            live_config,
            shutdown,
            tracker,
            retention,
            metrics_handle,
            persist,
            in_flight,
            in_force,
            llm_usage_sink,
            steerer_openrouter_key,
        }
        .into_base();
        let state = Self {
            base,
            remote_control_streams,
            remote_control_writers: Default::default(),
            analyzer_registry,
            filter_config,
            filter_service,
            system_replay: Arc::new(crate::filter::replay::ReplayRegistry::new()),
            injected_replay: Arc::new(crate::injected_replay::InjectedBlockRegistry::default()),
            composer,
            embedding_service,
            rerank_service,
            semantic: crate::semantic::SemanticHandle::default(),
            shed_registry,
            capture_admission_throttled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            poll_answers: crate::api::poll_answers::PollAnswers::default(),
            lesson_cache: Arc::new(ArcSwap::from_pointee(
                crate::lesson_cache::LessonSnapshot::default(),
            )),
            lesson_hooks: Default::default(),
            keeper_snapshot: Arc::new(ArcSwap::from_pointee(
                crate::lesson_cache::KeeperSnapshot::default(),
            )),
            keeper_seen: Arc::default(),
            steerer_registry,
            steerer_service,
            feature_toggle_service,
            settings_service,
            injection_gate,
            session_toggle_cache: Arc::new(dashmap::DashMap::new()),
            channel_link_attempted: Arc::new(dashmap::DashMap::new()),
            workspace_registration_cells: Arc::new(dashmap::DashMap::new()),
            workspace_roster_deliveries: Arc::default(),
            model_catalogue,
            openrouter_usage_cache: Arc::new(crate::api::usage::OpenRouterUsageCache::new()),
            resync_status: Arc::new(ArcSwap::from_pointee(crate::resync::ResyncStatus::default())),
            judge_llm,
            anthropic_api_key: llm_wiring::seed_anthropic_key_slot(),
            service_token: crate::service_token::ServiceToken::generate(),
            anthropic_cli: crate::anthropic_cli::AnthropicCliState::new(),
        };
        Ok(finish(state).await)
    }
}

struct Wired {
    store: Arc<RwLock<RequestStore>>,
    client: reqwest::Client,
    event_tx: tokio::sync::broadcast::Sender<crate::store::models::ProxyEvent>,
    config: ProxyConfig,
    live_config: Arc<mike_base::config::live::LiveConfig>,
    shutdown: CancellationToken,
    tracker: TaskTracker,
    retention: crate::store::retention::RetentionPolicy,
    metrics_handle: metrics_exporter_prometheus::PrometheusHandle,
    persist: Option<PersistHandle>,
    in_flight: Arc<crate::in_flight::InFlightRegistry>,
    in_force: crate::mike_state::InForce,
    llm_usage_sink: Option<Arc<dyn crate::llm::LlmUsageSink>>,
    steerer_openrouter_key: crate::llm::key::OpenRouterKeySlot,
}

impl Wired {
    fn into_base(
        self,
    ) -> (
        BaseState,
        crate::proxy::remote_control::ReplyStreams,
        Arc<crate::injection::InjectionGate>,
    ) {
        let remote_control_streams = crate::proxy::remote_control::ReplyStreams::default();
        let injection_gate = Arc::new(crate::injection::InjectionGate);
        let mail_push = Arc::new(super::mail_push::ProxyMailPush::new(
            crate::proxy::remote_control::inject::PushDeps {
                persist: self.persist.clone(),
                remote_control_streams: remote_control_streams.clone(),
                gate: injection_gate.clone(),
                store: self.store.clone(),
            },
        ));
        let session_places = self
            .persist
            .as_ref()
            .map(|persist| persist.session_place_map())
            .unwrap_or_default();
        let base = BaseState {
            store: self.store,
            client: self.client,
            event_tx: self.event_tx,
            config: Arc::new(self.config),
            live_config: self.live_config,
            shutdown: self.shutdown,
            tracker: self.tracker,
            retention: self.retention,
            request_count: Arc::new(AtomicU64::new(0)),
            last_request_at_unix: Arc::new(AtomicI64::new(0)),
            last_capturable_request_at_unix: Arc::new(AtomicI64::new(0)),
            started_at: std::time::Instant::now(),
            metrics_handle: self.metrics_handle,
            persist: self.persist,
            in_flight: self.in_flight,
            change_feed: crate::change_feed::ChangeFeed::new(),
            in_force: self.in_force,
            llm_usage_sink: self.llm_usage_sink,
            steerer_openrouter_key: self.steerer_openrouter_key,
            mail_push,
            code_notes: Arc::new(mike_base::code_notes::CodeNotes::default()),
            session_places,
        };
        (base, remote_control_streams, injection_gate)
    }
}

fn warn_retired_correction(config: &ProxyConfig) {
    if config.steerer.correction.enabled {
        tracing::warn!(
            "steerer.correction is set, but the correction classifier is retired; the setting is ignored"
        );
    }
}

async fn finish(state: AppState) -> AppState {
    start_project_state(&state).await;
    log_constructed(&state);
    state
}

async fn start_project_state(state: &AppState) {
    let Some(persist) = state.persist.as_ref() else {
        return;
    };
    use crate::store::persistence::project_state::refresh;
    adopt_joined_host_machine(persist).await;
    let locations = refresh::generation_subscription(&state.change_feed);
    let sessions = refresh::session_subscription(&state.change_feed);
    let location_checkpoint = refresh::initial_load(persist, refresh::PROJECT_LOCATIONS, || {
        refresh::refresh_locations(persist)
    })
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "project locations: initial load failed; follower will retry");
        refresh::Checkpoint::pending(refresh::PROJECT_LOCATIONS)
    });
    let session_checkpoint = refresh::initial_load(persist, refresh::SESSION_PROJECTS, || {
        refresh::load_session_projects(persist, &state.session_places)
    })
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "session projects: initial load failed; follower will retry");
        refresh::Checkpoint::pending(refresh::SESSION_PROJECTS)
    });
    spawn_project_state_followers(
        state,
        persist,
        locations,
        sessions,
        location_checkpoint,
        session_checkpoint,
    );
}

async fn adopt_joined_host_machine(persist: &PersistHandle) {
    if persist.host_machine().is_some() {
        return;
    }
    let Ok(identity) = crate::machine_identity::load_default().await else {
        return;
    };
    match persist.machine_joined(identity.machine_uuid).await {
        Ok(true) => persist.set_host_machine(identity.machine_uuid),
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(%error, "project state: could not check whether this machine has joined");
        }
    }
}

fn spawn_project_state_followers(
    state: &AppState,
    persist: &PersistHandle,
    locations: crate::change_feed::DirtySessions,
    sessions: crate::change_feed::DirtySessions,
    location_checkpoint: crate::store::persistence::project_state::refresh::Checkpoint,
    session_checkpoint: crate::store::persistence::project_state::refresh::Checkpoint,
) {
    use crate::store::persistence::project_state::refresh;
    refresh::spawn_location_refresher(
        persist.clone(),
        state.change_feed.clone(),
        locations,
        state.shutdown(),
        location_checkpoint,
    );
    refresh::spawn_session_project_sync(
        persist.clone(),
        state.change_feed.clone(),
        sessions,
        state.shutdown(),
        state.session_places.clone(),
        session_checkpoint,
    );
    if let Some(filters) = state.filter_service() {
        filters.spawn_rule_follower(state.change_feed.clone(), state.shutdown());
    }
}

fn log_constructed(state: &AppState) {
    debug_assert!(Arc::strong_count(state.analyzer_registry()) >= 2);
    tracing::debug!(
        persist_active = state.persist().is_some(),
        "AppState constructed"
    );
}
