use crate::anthropic_fixtures;
use crate::test_db;

use std::sync::Arc;

use anthropic_fixtures::{MockResponse, RequestBody};
use axum::routing::post;
use axum::{Json, Router};
use mike::app::{inspect_router_on, proxy_router};
use mike::config::ProxyConfig;
use mike::state::AppState;
use tokio::net::TcpListener;
use tokio::sync::Notify;

struct Running {
    proxy_url: String,
    inspect_url: String,
    state: AppState,
}

async fn start(upstream_url: &str, database_url: &str) -> anyhow::Result<Running> {
    let config = ProxyConfig::try_parse_from([
        "mike",
        "--upstream-url",
        upstream_url,
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:0",
        "--persist-enabled",
        "1",
        "--database-url",
        database_url,
    ])?;
    let state = AppState::new(config).await?;
    let shutdown = state.shutdown();
    let proxy_listener = TcpListener::bind("127.0.0.1:0").await?;
    let proxy_url = format!("http://{}", proxy_listener.local_addr()?);
    let inspect_listener = TcpListener::bind("127.0.0.1:0").await?;
    let inspect_addr = inspect_listener.local_addr()?;
    let proxy_app = proxy_router(state.clone());
    let inspect_app = inspect_router_on(state.clone(), inspect_addr);
    let proxy_shutdown = shutdown.clone();
    tokio::spawn(async move {
        let _ = axum::serve(proxy_listener, proxy_app)
            .with_graceful_shutdown(async move { proxy_shutdown.cancelled().await })
            .await;
    });
    tokio::spawn(async move {
        let _ = axum::serve(
            inspect_listener,
            inspect_app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .with_graceful_shutdown(async move { shutdown.cancelled().await })
        .await;
    });
    Ok(Running {
        proxy_url,
        inspect_url: format!("http://{inspect_addr}"),
        state,
    })
}

struct HeldUpstream {
    url: String,
    answer: Arc<Notify>,
}

impl HeldUpstream {
    async fn start(message_id: &str) -> anyhow::Result<Self> {
        let answer = Arc::new(Notify::new());
        let held = answer.clone();
        let body = MockResponse::new(message_id)
            .text("ack")
            .usage(5, 1)
            .build();
        let app = Router::new().route(
            "/v1/messages",
            post(move || async move {
                held.notified().await;
                Json(body)
            }),
        );
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        tokio::spawn(async move { axum::serve(listener, app).await });
        Ok(Self { url, answer })
    }
}

async fn listed_in_flight(
    client: &reqwest::Client,
    running: &Running,
    session: &str,
) -> anyhow::Result<Option<(u64, String)>> {
    let resp = client
        .get(format!(
            "{}/api/sessions/{session}/requests",
            running.inspect_url
        ))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Ok(None);
    }
    let page: serde_json::Value = resp.json().await?;
    Ok(page["requests"].as_array().and_then(|rows| {
        rows.iter().find_map(|row| {
            let status = row["status"].as_str()?;
            matches!(status, "Pending" | "Streaming")
                .then(|| (row["id"].as_u64().unwrap_or_default(), status.to_owned()))
        })
    }))
}

#[tokio::test]
async fn in_flight_request_is_listed_in_session_requests_before_its_row_exists()
-> anyhow::Result<()> {
    let Some(test_db_factory) = test_db::TestDb::bootstrap().await? else {
        return Ok(());
    };
    let test_db = test_db_factory.acquire_isolated().await?;
    let upstream = HeldUpstream::start("msg_in_flight_listed").await?;
    let running = start(&upstream.url, &test_db.database_url).await?;
    let session = uuid::Uuid::new_v4().to_string();
    let client = reqwest::Client::new();
    let sent = {
        let client = client.clone();
        let url = format!("{}/v1/messages", running.proxy_url);
        let session = session.clone();
        tokio::spawn(async move {
            client
                .post(url)
                .header("x-api-key", "sk-test")
                .header("anthropic-version", "2023-06-01")
                .header("x-claude-code-session-id", session)
                .json(
                    &RequestBody::default()
                        .content("hello")
                        .max_tokens(16)
                        .build(),
                )
                .send()
                .await
        })
    };

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let listed = loop {
        if let Some(found) = listed_in_flight(&client, &running, &session).await? {
            break found;
        }
        anyhow::ensure!(
            std::time::Instant::now() < deadline,
            "the in-flight request never appeared in the session's requests"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    let pool = sqlx::PgPool::connect(&test_db.database_url).await?;
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM requests.requests WHERE id = $1")
        .bind(listed.0 as i64)
        .fetch_one(&pool)
        .await?;
    assert_eq!(rows, 0, "an in-flight request has no requests.requests row");

    upstream.answer.notify_one();
    let resp = sent.await??;
    assert_eq!(resp.status(), 200);
    let _ = resp.bytes().await?;
    running.state.shutdown().cancel();
    pool.close().await;
    test_db.cleanup().await?;
    Ok(())
}
