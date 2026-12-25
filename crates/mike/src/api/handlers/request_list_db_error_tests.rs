use reqwest::StatusCode;
use serde_json::Value;

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::test_support::TestDb;

#[tokio::test]
async fn list_requests_with_a_failed_query_answers_503_not_an_empty_list() -> anyhow::Result<()> {
    let Some(bootstrap) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = bootstrap.acquire().await?;
    let persist = db.persist().await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    persist.pool().close().await;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = crate::app::inspect_router_on(state, listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    let session = uuid::Uuid::new_v4();
    let response = reqwest::get(format!("{base}/api/requests?session_id={session}")).await?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    server.abort();

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "answered {body}");
    assert!(body["error"].is_string(), "no reason given: {body}");
    db.cleanup().await
}
