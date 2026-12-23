use std::str::FromStr;
use std::time::{Duration, Instant};

use serde_json::json;
use sqlx::postgres::PgConnectOptions;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::db_helpers::start_proxy_with_db_wait;
use crate::test_db::TestDb;

const CAPTURE_WAIT: Duration = Duration::from_secs(1);

const ANSWER: &str = concat!(
    "event: message_start\n",
    r#"data: {"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"m","content":[],"usage":{"input_tokens":1,"output_tokens":1}}}"#,
    "\n\nevent: message_stop\n",
    r#"data: {"type":"message_stop"}"#,
    "\n\n",
);

async fn relay_to(database_url: &str) -> anyhow::Result<(JoinHandle<()>, String)> {
    let options = PgConnectOptions::from_str(database_url)?;
    let target = format!("{}:{}", options.get_host(), options.get_port());
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let relayed = database_url.replace(&target, &listener.local_addr()?.to_string());
    anyhow::ensure!(
        relayed != database_url,
        "the relay stands before the database"
    );
    Ok((tokio::spawn(relay(listener, target)), relayed))
}

async fn relay(listener: TcpListener, target: String) {
    let mut open = JoinSet::new();
    while let Ok((mut client, _)) = listener.accept().await {
        let target = target.clone();
        open.spawn(async move {
            if let Ok(mut server) = TcpStream::connect(target).await {
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            }
        });
    }
}

async fn answered_after(proxy_url: &str, session: &str) -> anyhow::Result<Duration> {
    let asked = Instant::now();
    let answer = reqwest::Client::new()
        .post(format!("{proxy_url}/v1/messages"))
        .header("x-claude-code-session-id", session)
        .header("x-api-key", "sk-test")
        .header("anthropic-version", "2023-06-01")
        .json(
            &json!({"model": "claude-sonnet-4-5", "max_tokens": 16, "stream": true,
            "messages": [{"role": "user", "content": "hello"}]}),
        )
        .send()
        .await?
        .text()
        .await?;
    anyhow::ensure!(answer == ANSWER, "answered {answer}");
    Ok(asked.elapsed())
}

#[tokio::test]
async fn request_database_known_gone_is_forwarded_without_waiting_for_it() -> anyhow::Result<()> {
    let upstream = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(ANSWER, "text/event-stream"))
        .mount(&upstream)
        .await;
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_shared().await?;
    let (relay, relayed) = relay_to(&db.database_url).await?;
    let (proxy_url, _inspect, shutdown) =
        start_proxy_with_db_wait(&upstream.uri(), &relayed, CAPTURE_WAIT).await?;
    let session = uuid::Uuid::new_v4().to_string();
    answered_after(&proxy_url, &session).await?;

    relay.abort();
    let _ = relay.await;
    answered_after(&proxy_url, &session).await?;
    let next = answered_after(&proxy_url, &session).await?;

    assert!(next < CAPTURE_WAIT, "the next request waited {next:?}");
    shutdown.cancel();
    Ok(())
}
