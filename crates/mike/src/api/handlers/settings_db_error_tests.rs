use std::sync::Arc;

use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::config::{ProxyConfig, SettingsWriteGuard};
use crate::settings::service::SettingsService;
use crate::state::AppState;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn shown<'a>(body: &'a Value, key: &str) -> Option<&'a Value> {
    body["settings"]
        .as_array()?
        .iter()
        .find(|entry| entry["key"] == key)
        .map(|entry| &entry["value"])
}

#[tokio::test]
async fn list_settings_with_a_failed_read_answers_503_not_the_compiled_defaults()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    let service = SettingsService::reconcile_on_startup(
        state.in_force.clone(),
        Arc::new(Mutex::new(SettingsWriteGuard)),
        persist.clone(),
    )
    .await?;
    service.set("judge_worker.batch_size", json!(17)).await?;
    state.settings_service = Some(service);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = crate::app::inspect_router_on(state, listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    let healthy: Value = reqwest::get(format!("{base}/api/settings"))
        .await?
        .json()
        .await?;
    persist.pool().close().await;
    let response = reqwest::get(format!("{base}/api/settings")).await?;
    let status = response.status();
    let failed: Value = response.json().await.unwrap_or(Value::Null);
    server.abort();

    assert_eq!(shown(&healthy, "judge_worker.batch_size"), Some(&json!(17)));
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "answered with {:?}",
        shown(&failed, "judge_worker.batch_size")
    );
    db.cleanup().await
}
