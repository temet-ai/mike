use std::net::SocketAddr;

use figment::providers::Format as _;
use mike::app::proxy_router;
use mike::config::ProxyConfig;
use mike::state::AppState;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

pub(super) async fn boot_proxy_recall(
    upstream_url: &str,
    database_url: &str,
    enabled: bool,
) -> anyhow::Result<(AppState, String, CancellationToken)> {
    let tmp = tempfile::TempDir::new()?;
    let toml_path = tmp.path().join("config.toml");
    std::fs::write(
        &toml_path,
        format!(
            "persist_enabled = true\ndatabase_url = \"{database_url}\"\n\n[recall_injector]\nenabled = {enabled}\nmax_lessons_per_topic = 5\n\n[lesson_worker]\nenabled = false\n"
        ),
    )?;

    mike::feature_settings::install();
    let base = figment::Figment::from(figment::providers::Serialized::defaults(
        ProxyConfig::default(),
    ))
    .merge(figment::providers::Toml::file(&toml_path));
    let mut config: ProxyConfig = base
        .extract()
        .map_err(|e| anyhow::anyhow!("recall e2e proxy config extract: {e}"))?;
    config.proxy_listen_addr = "127.0.0.1:0".to_string();
    config.inspect_listen_addr = "127.0.0.1:0".to_string();
    config.upstream_url = upstream_url.to_string();

    let state = AppState::new(config).await?;
    mike::lesson_delivery::hooks::install(&state);
    let shutdown = state.shutdown();

    let proxy_listener = TcpListener::bind("127.0.0.1:0").await?;
    let proxy_addr: SocketAddr = proxy_listener.local_addr()?;
    let proxy_app = proxy_router(state.clone());

    let proxy_shutdown = shutdown.clone();
    tokio::spawn(async move {
        axum::serve(proxy_listener, proxy_app)
            .with_graceful_shutdown(async move { proxy_shutdown.cancelled().await })
            .await
            .ok();
    });
    tokio::task::yield_now().await;

    Ok((state, format!("http://{proxy_addr}"), shutdown))
}
