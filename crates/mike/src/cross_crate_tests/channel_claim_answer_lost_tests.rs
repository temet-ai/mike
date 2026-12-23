use serde_json::{Value, json};
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::TestDb;

async fn claimed(base: &str, session: Uuid, claim: Uuid) -> anyhow::Result<Vec<String>> {
    let answer: Value = reqwest::Client::new()
        .post(format!(
            "{base}/api/workspace/sessions/{session}/channel/claim"
        ))
        .json(&json!({"channel": true, "claim_id": claim}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let messages = answer["messages"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("no messages in {answer}"))?;
    Ok(messages
        .iter()
        .filter_map(|message| message["message_uuid"].as_str().map(str::to_owned))
        .collect())
}

#[tokio::test]
async fn channel_claim_repeated_after_a_lost_answer_gets_the_same_mail_again() -> anyhow::Result<()>
{
    let Some(bootstrap) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = bootstrap.acquire().await?;
    let persist = db.persist().await?;
    let session = Uuid::new_v4();
    persist
        .launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    let first = Uuid::new_v4();
    persist
        .launch()
        .insert_message(first, session, None, "do not lose me")
        .await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = crate::app::inspect_router_on(state, listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });

    let lost = Uuid::new_v4();
    assert_eq!(
        claimed(&base, session, lost).await?,
        vec![first.to_string()]
    );
    let second = Uuid::new_v4();
    persist
        .launch()
        .insert_message(second, session, None, "sent during the outage")
        .await?;
    assert_eq!(
        claimed(&base, session, lost).await?,
        vec![first.to_string(), second.to_string()],
        "the claim whose answer never arrived must be answered again"
    );
    assert!(
        claimed(&base, session, Uuid::new_v4()).await?.is_empty(),
        "a new claim says the last answer arrived, so nothing is sent twice"
    );
    server.abort();
    db.cleanup().await
}
