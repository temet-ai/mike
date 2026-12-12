use std::sync::Arc;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::questions::key;
use super::state::{Candidate, Reason};
use super::{fill, verdict};
use crate::llm::OpenRouterClient;
use crate::llm::decisions::env::DecisionEnv;
use crate::settings::SettingsOverlay;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn candidate(session_id: i64) -> Candidate {
    Candidate {
        session_id,
        first_prompt: "rename a to first".to_owned(),
        project_path: Some("/work/app".to_owned()),
        origin: "direct",
        turn_count: 1,
        reason: Reason::ShortSingleTurn,
    }
}

#[tokio::test]
async fn probe_skips_session_with_known_kind() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let known = 987_654_201;
    let open = 987_654_202;
    sqlx::query(
        "INSERT INTO sessions.sessions
             (id, session_uuid, project_id, kind, kind_rule, first_seen, last_seen)
         OVERRIDING SYSTEM VALUE VALUES
             ($1, $3, $5, 'print', 'path', now(), now()),
             ($2, $4, $5, NULL, NULL, now(), now())",
    )
    .bind(known)
    .bind(open)
    .bind(uuid::Uuid::new_v4())
    .bind(uuid::Uuid::new_v4())
    .bind(persist.sentinel_project_id().await?)
    .execute(persist.pool())
    .await?;
    let server = MockServer::start().await;
    let reply = json!({
        "model": "typesafe/jev-1.14",
        "answers": { key(open): {"type": "noul", "noul": 0.9} },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    });
    Mock::given(method("POST"))
        .and(path("/alpha/decisions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(reply))
        .mount(&server)
        .await;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?;
    let env = DecisionEnv::new(
        client,
        persist.clone(),
        true,
        Arc::new(SettingsOverlay::default()),
    );

    fill(&env, vec![candidate(known), candidate(open)]).await;

    let requests = server.received_requests().await.unwrap_or_default();
    assert_eq!(requests.len(), 1);
    let Some(first) = requests.first() else {
        anyhow::bail!("no decision request reached the stub");
    };
    let body = String::from_utf8_lossy(&first.body).into_owned();
    assert!(!body.contains(&key(known)), "asked about {known}: {body}");
    assert_eq!(verdict(known), None);
    assert_eq!(verdict(open), Some(true));
    persist.pool().close().await;
    db.cleanup().await
}
