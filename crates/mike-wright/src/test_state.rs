use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64};

use arc_swap::ArcSwap;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::base_state::{BaseState, NoMailPush};
use crate::config::ProxyConfig;
use crate::config::live::LiveConfig;
use crate::config::persist_bootstrap::build_persist_handle;
use crate::in_flight::InFlightRegistry;
use crate::mike_state::InForce;
use crate::store::RequestStore;
use crate::store::persistence::SchemaPolicy;
use crate::store::retention::RetentionPolicy;
use crate::wright::state::WrightState;

fn config(database_url: &str) -> anyhow::Result<ProxyConfig> {
    Ok(ProxyConfig::try_parse_from([
        "mike",
        "--upstream-url",
        "https://api.anthropic.com",
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:0",
        "--persist-enabled",
        "1",
        "--database-url",
        database_url,
    ])?)
}

pub(crate) async fn base_state(database_url: &str) -> anyhow::Result<BaseState> {
    let config = config(database_url)?;
    let persist = build_persist_handle(&config, SchemaPolicy::Migrate).await?;
    let in_force = InForce::from_config(&config);
    if let Some(handle) = persist.as_ref() {
        handle.attach_in_force(&in_force);
    }
    let session_places = persist
        .as_ref()
        .map(|handle| handle.session_place_map())
        .unwrap_or_default();
    let retention = RetentionPolicy::default();
    let (event_tx, _) = tokio::sync::broadcast::channel(256);
    Ok(BaseState {
        store: Arc::new(RwLock::new(RequestStore::new(retention.clone()))),
        client: reqwest::Client::new(),
        event_tx,
        live_config: Arc::new(LiveConfig::new(config.clone(), config.clone())),
        in_flight: Arc::new(InFlightRegistry::with_capacity(1)),
        config: Arc::new(config),
        shutdown: CancellationToken::new(),
        tracker: TaskTracker::new(),
        retention,
        request_count: Arc::new(AtomicU64::new(0)),
        last_request_at_unix: Arc::new(AtomicI64::new(0)),
        last_capturable_request_at_unix: Arc::new(AtomicI64::new(0)),
        started_at: std::time::Instant::now(),
        metrics_handle: crate::metrics::install_recorder()?,
        persist,
        change_feed: crate::change_feed::ChangeFeed::new(),
        in_force,
        llm_usage_sink: None,
        steerer_openrouter_key: Arc::new(ArcSwap::from_pointee(None)),
        mail_push: Arc::new(NoMailPush),
        code_notes: Arc::default(),
        session_places,
    })
}

pub(crate) async fn wright_state(database_url: &str) -> anyhow::Result<WrightState> {
    Ok(WrightState {
        base: base_state(database_url).await?,
        settings: None,
        rules: None,
    })
}
