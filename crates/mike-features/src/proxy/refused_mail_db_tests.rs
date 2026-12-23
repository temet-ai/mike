use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::config::ProxyConfig;
use crate::conversation::NO_REPLY;
use crate::injected_replay::RecordKey;
use crate::proxy::engine::carried::CarriedReminders;
use crate::proxy::handler::proxy_handler;
use crate::reminders::appender::append_block_to_last_user_message;
use crate::state::AppState;
use crate::store::models::{ReminderSource, SystemReminder};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

const MAIL: &str = "the migration was renumbered to 41";
const LANE: &str = "lane";

struct Env {
    db: TestDbHandle,
    state: AppState,
    upstream: MockServer,
    session: Uuid,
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
    let session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(session)
    .bind(project)
    .execute(persist.pool())
    .await?;
    persist
        .launch()
        .insert_message(Uuid::new_v4(), session, None, MAIL)
        .await?;
    Ok(Some(Env {
        db,
        state,
        upstream,
        session,
    }))
}

impl Env {
    fn persist(&self) -> anyhow::Result<&PersistHandle> {
        self.state
            .persist()
            .ok_or_else(|| anyhow::anyhow!("persistence is on"))
    }

    fn body(&self, messages: &[&[&str]]) -> anyhow::Result<Vec<u8>> {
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
        Ok(serde_json::to_vec(&body)?)
    }

    fn request(&self, messages: &[&[&str]]) -> anyhow::Result<Request<Body>> {
        Ok(Request::builder()
            .method("POST")
            .uri("/v1/messages")
            .header("x-api-key", "sk-test")
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .header("x-claude-code-session-id", self.session.to_string())
            .body(Body::from(self.body(messages)?))?)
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

    async fn mail_uuid(&self) -> anyhow::Result<Uuid> {
        Ok(
            sqlx::query_scalar("SELECT message_uuid FROM mailbox.messages WHERE body = $1")
                .bind(MAIL)
                .fetch_one(self.persist()?.pool())
                .await?,
        )
    }

    fn carried(&self, message_uuid: Uuid, replay: Option<RecordKey>) -> CarriedReminders {
        let mail = SystemReminder {
            payload: MAIL.to_owned(),
            source: ReminderSource::SessionMailbox {
                message_uuid,
                from_session_uuid: None,
            },
        };
        CarriedReminders::new(&self.state, &self.session.to_string(), vec![mail], replay)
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
async fn mail_in_a_request_refused_for_what_it_holds_goes_out_again_with_an_unchanged_resend()
-> anyhow::Result<()> {
    let Some(env) = boot_with_mail(&[refusal(400)]).await? else {
        return Ok(());
    };
    assert_eq!(env.prompt(&["first prompt"]).await?, 400);
    assert_eq!(env.prompt(&["first prompt"]).await?, 200);
    assert_eq!(env.copies_of_the_mail_in_request(1).await?, 1);
    env.close().await
}

#[tokio::test]
async fn mail_in_a_request_refused_for_what_it_holds_stays_out_of_the_next_prompt()
-> anyhow::Result<()> {
    let Some(env) = boot_with_mail(&[refusal(400)]).await? else {
        return Ok(());
    };
    assert_eq!(env.prompt(&["first prompt"]).await?, 400);
    assert_eq!(env.prompt(&["first prompt", "second prompt"]).await?, 200);
    assert_eq!(
        env.copies_of_the_mail_in_request(1).await?,
        0,
        "mail that may be what upstream refuses must not stop the session for good"
    );
    env.close().await
}

#[tokio::test]
async fn mail_cut_from_a_request_upstream_accepted_is_not_handed_back() -> anyhow::Result<()> {
    let Some(env) = boot_with_mail(&[]).await? else {
        return Ok(());
    };
    let message = env.mail_uuid().await?;
    assert!(env.persist()?.launch().claim_message(message).await?);
    env.carried(message, None)
        .not_delivered(reqwest::StatusCode::OK)
        .await;
    assert!(env.mail_is_claimed().await?);
    env.close().await
}

#[tokio::test]
async fn mail_that_could_not_be_handed_back_still_goes_out_with_an_unchanged_resend()
-> anyhow::Result<()> {
    let Some(env) = boot_with_mail(&[]).await? else {
        return Ok(());
    };
    let prompt = env.body(&[&["first prompt"]])?;
    let sent = append_block_to_last_user_message(&prompt, MAIL)
        .map_err(|refusal| anyhow::anyhow!("the mail appends to the prompt: {refusal:?}"))?;
    let captured = env
        .state
        .injected_replay
        .capture(LANE, &prompt, &sent, &NO_REPLY);
    assert!(!captured.is_empty(), "the mail is captured");
    for database_is_gone in [false, true] {
        if database_is_gone {
            env.persist()?.pool().close().await;
        }
        let key = RecordKey {
            lane: LANE.to_owned(),
            identities: captured.iter().map(|record| record.identity).collect(),
        };
        env.carried(Uuid::new_v4(), Some(key))
            .not_delivered(reqwest::StatusCode::SERVICE_UNAVAILABLE)
            .await;

        let resent = env.state.injected_replay.replay(LANE, &prompt);
        assert_eq!(
            resent.map(|(body, _)| body),
            Some(Bytes::from(sent.clone()))
        );
    }
    env.close().await
}
