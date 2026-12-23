use mike::app::proxy_router;
use mike::config::ProxyConfig;
use mike::state::AppState;
use serde_json::json;
use tokio::net::TcpListener;

#[tokio::test]
async fn request_refused_for_capacity_ends_as_a_finished_entry() -> anyhow::Result<()> {
    mike::feature_settings::install();
    let config = ProxyConfig::try_parse_from([
        "mike",
        "--upstream-url",
        "http://127.0.0.1:1",
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:0",
        "--persist-enabled",
        "0",
        "--max-in-flight",
        "1",
    ])?;
    let state = AppState::new(config).await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/v1/messages", listener.local_addr()?);
    let app = proxy_router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    let _held = mike::state::register_in_flight_for_tests(&state, "synthetic".into());

    let refused = reqwest::Client::new()
        .post(url)
        .header("x-api-key", "sk-test-key")
        .header("anthropic-version", "2023-06-01")
        .header("x-claude-code-session-id", uuid::Uuid::new_v4().to_string())
        .json(&json!({
            "model": "claude-sonnet-4-20250514",
            "max_tokens": 100,
            "messages": [{"role": "user", "content": "go on"}]
        }))
        .send()
        .await?;

    assert_eq!(refused.status(), 503);
    let store = state.store.read().await;
    let open: Vec<String> = store
        .recent(50)
        .iter()
        .filter(|request| !request.status.is_terminal())
        .map(|request| format!("{} {}", request.id, request.status))
        .collect();
    assert!(open.is_empty(), "{open:?}");
    Ok(())
}
