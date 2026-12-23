use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::config::ProxyConfig;
use crate::proxy::handler::proxy_handler;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

const MAIL: &str = "the migration was renumbered to 41";

struct Env {
    db: TestDbHandle,
    state: AppState,
    upstream: MockServer,
    session: Uuid,
    sender: Uuid,
}

fn refusal(status: u16) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({
        "type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}
    }))
}

async fn boot_with_mail(refusals: &[ResponseTemplate]) -> anyhow::Result<Option<Env>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(None);
    };
    let upstream = MockServer::start().await;
    for refusal in refusals {
        Mock::given(method("POST"))
            .respond_with(refusal.clone())
            .up_to_n_times(1)
            .mount(&upstream)
            .await;
    }
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-sonnet-4-20250514",
            "content": [{"type": "text", "text": "ok"}], "stop_reason": "end_turn",
            "stop_sequence": null, "usage": {"input_tokens": 1, "output_tokens": 1}
        })))
        .mount(&upstream)
        .await;
    let config = ProxyConfig::try_parse_from([
        "mike",
        "--upstream-url",
        &upstream.uri(),
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:0",
        "--persist-enabled",
        "1",
        "--database-url",
        &db.database_url,
    ])?;
    let state = AppState::new(config).await?;
    let persist = state
        .persist()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("persistence is on"))?;
    let project = seed_project(persist.pool(), "/tmp/refused-mail").await?;
    let (session, sender) = (Uuid::new_v4(), Uuid::new_v4());
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         SELECT s.uuid, $2, now(), now() FROM unnest($1::uuid[]) AS s(uuid)",
    )
    .bind(vec![session, sender])
    .bind(project)
    .execute(persist.pool())
    .await?;
    persist
        .launch()
        .insert_message(Uuid::new_v4(), session, Some(sender), MAIL)
        .await?;
    Ok(Some(Env {
        db,
        state,
        upstream,
        session,
        sender,
    }))
}

impl Env {
    fn persist(&self) -> anyhow::Result<&PersistHandle> {
        self.state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("persistence is on"))
    }

    fn request(&self, messages: &[&[&str]]) -> anyhow::Result<Request<Body>> {
        let messages: Vec<Value> = messages
            .iter()
            .map(|texts| {
                let content: Vec<Value> = texts
                    .iter()
                    .map(|text| json!({"type": "text", "text": text}))
                    .collect();
                json!({"role": "user", "content": content})
            })
            .collect();
        let body = json!({
            "model": "claude-sonnet-4-20250514", "max_tokens": 64,
            "system": [{"type": "text", "text": "Working directory: /tmp/refused-mail\n"}],
            "messages": messages
        });
        Ok(Request::builder()
            .method("POST")
            .uri("/v1/messages")
            .header("x-api-key", "sk-test")
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .header("x-claude-code-session-id", self.session.to_string())
            .body(Body::from(serde_json::to_vec(&body)?))?)
    }

    async fn send(&self, messages: &[&[&str]]) -> anyhow::Result<u16> {
        let response = proxy_handler(State(self.state.clone()), self.request(messages)?)
            .await
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        let status = response.status().as_u16();
        response.into_body().collect().await?;
        Ok(status)
    }

    async fn prompt(&self, texts: &[&str]) -> anyhow::Result<u16> {
        self.send(&[texts]).await
    }

    async fn requests_upstream_saw(&self) -> anyhow::Result<usize> {
        Ok(self
            .upstream
            .received_requests()
            .await
            .ok_or_else(|| anyhow::anyhow!("the upstream records requests"))?
            .len())
    }

    async fn mail_is_claimed(&self) -> anyhow::Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT claimed_at IS NOT NULL FROM mailbox.messages WHERE body = $1",
        )
        .bind(MAIL)
        .fetch_one(self.persist()?.pool())
        .await?)
    }

    async fn wait_until_the_mail_is_handed_back(&self) -> anyhow::Result<()> {
        tokio::time::timeout(Duration::from_secs(5), async {
            while self.mail_is_claimed().await? {
                tokio::task::yield_now().await;
            }
            anyhow::Ok(())
        })
        .await?
    }

    async fn mail_to_the_sender(&self) -> anyhow::Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT m.body FROM mailbox.messages m
               JOIN sessions.sessions s ON s.id = m.to_session_id
              WHERE s.session_uuid = $1",
        )
        .bind(self.sender)
        .fetch_all(self.persist()?.pool())
        .await?)
    }

    async fn copies_of_the_mail_in_request(&self, index: usize) -> anyhow::Result<usize> {
        let received = self
            .upstream
            .received_requests()
            .await
            .ok_or_else(|| anyhow::anyhow!("the upstream records requests"))?;
        let request = received
            .get(index)
            .ok_or_else(|| anyhow::anyhow!("the upstream saw {} requests", received.len()))?;
        Ok(String::from_utf8_lossy(&request.body).matches(MAIL).count())
    }

    async fn close(self) -> anyhow::Result<()> {
        self.state.shutdown().cancel();
        self.db.cleanup().await?;
        Ok(())
    }
}

#[tokio::test]
async fn mail_in_a_request_upstream_refused_arrives_with_the_next_prompt() -> anyhow::Result<()> {
    let Some(env) = boot_with_mail(&[refusal(529)]).await? else {
        return Ok(());
    };
    assert_eq!(env.prompt(&["first prompt"]).await?, 529);
    assert_eq!(env.copies_of_the_mail_in_request(0).await?, 1);

    assert_eq!(env.prompt(&["first prompt", "second prompt"]).await?, 200);

    assert_eq!(
        env.copies_of_the_mail_in_request(1).await?,
        1,
        "the only request that carried the mail was refused, so the session never read it"
    );
    env.close().await
}

#[tokio::test]
async fn mail_in_a_refused_request_sent_again_unchanged_arrives_once() -> anyhow::Result<()> {
    let Some(env) = boot_with_mail(&[refusal(529)]).await? else {
        return Ok(());
    };
    assert_eq!(env.prompt(&["first prompt"]).await?, 529);
    assert_eq!(env.prompt(&["first prompt"]).await?, 200);
    assert_eq!(env.copies_of_the_mail_in_request(1).await?, 1);
    env.close().await
}

#[tokio::test]
async fn mail_in_a_refused_request_arrives_once_when_the_next_prompt_is_a_message_of_its_own()
-> anyhow::Result<()> {
    let Some(env) = boot_with_mail(&[refusal(529)]).await? else {
        return Ok(());
    };
    assert_eq!(env.prompt(&["first prompt"]).await?, 529);
    assert_eq!(
        env.send(&[&["first prompt"], &["second prompt"]]).await?,
        200
    );
    assert_eq!(env.copies_of_the_mail_in_request(1).await?, 1);

    assert_eq!(
        env.send(&[&["first prompt"], &["second prompt"], &["third prompt"]])
            .await?,
        200
    );
    assert_eq!(
        env.copies_of_the_mail_in_request(2).await?,
        1,
        "the mail stays where the model read it and is not added again"
    );
    env.close().await
}

#[tokio::test]
async fn mail_in_a_request_that_never_reached_upstream_arrives_with_the_next_prompt()
-> anyhow::Result<()> {
    let Some(mut env) = boot_with_mail(&[]).await? else {
        return Ok(());
    };
    let reachable = env.state.config.clone();
    env.state.base.config = Arc::new(ProxyConfig {
        upstream_url: "http://127.0.0.1:1".to_owned(),
        ..reachable.as_ref().clone()
    });
    assert!(env.prompt(&["first prompt"]).await.is_err());
    env.wait_until_the_mail_is_handed_back().await?;
    env.state.base.config = reachable;

    assert_eq!(env.prompt(&["first prompt", "second prompt"]).await?, 200);
    assert_eq!(env.copies_of_the_mail_in_request(0).await?, 1);
    env.close().await
}

#[tokio::test]
async fn mail_in_a_request_the_client_gave_up_on_arrives_with_the_next_prompt() -> anyhow::Result<()>
{
    let unanswered = refusal(529).set_delay(Duration::from_secs(60));
    let Some(env) = boot_with_mail(&[unanswered]).await? else {
        return Ok(());
    };
    let abandoned = tokio::spawn(proxy_handler(
        State(env.state.clone()),
        env.request(&[&["first prompt"]])?,
    ));
    tokio::time::timeout(Duration::from_secs(5), async {
        while env.requests_upstream_saw().await? == 0 {
            tokio::task::yield_now().await;
        }
        anyhow::Ok(())
    })
    .await??;
    abandoned.abort();
    assert!(abandoned.await.is_err_and(|error| error.is_cancelled()));
    env.wait_until_the_mail_is_handed_back().await?;

    assert_eq!(env.prompt(&["first prompt", "second prompt"]).await?, 200);
    assert_eq!(env.copies_of_the_mail_in_request(1).await?, 1);
    env.close().await
}

#[tokio::test]
async fn mail_in_two_requests_refused_for_what_they_hold_is_given_up_and_the_sender_is_told()
-> anyhow::Result<()> {
    let Some(env) = boot_with_mail(&[refusal(400), refusal(400)]).await? else {
        return Ok(());
    };
    assert_eq!(env.prompt(&["first prompt"]).await?, 400);
    assert_eq!(env.prompt(&["first prompt", "second prompt"]).await?, 400);
    assert_eq!(env.copies_of_the_mail_in_request(1).await?, 1);
    assert_eq!(
        env.prompt(&["first prompt", "second prompt", "third prompt"])
            .await?,
        200
    );
    assert_eq!(
        env.copies_of_the_mail_in_request(2).await?,
        0,
        "mail that may be what upstream refuses must not stop the session for good"
    );
    let told = env.mail_to_the_sender().await?;
    assert_eq!(told.len(), 1);
    assert!(told[0].starts_with("[mike mail] Not delivered"), "{told:?}");
    env.close().await
}
