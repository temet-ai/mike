use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::launch::herdr::prompt::blocked_jev::{ask_about, named_key};
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::{trace, typed_stub};
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn open(screen: &str) -> OpenScreen {
    OpenScreen {
        item_key: "screen:1".to_owned(),
        group_key: "screen:1".to_owned(),
        decided_at: DateTime::UNIX_EPOCH,
        screen: screen.to_owned(),
        incumbent: Some("permission_prompt".to_owned()),
        signature: None,
    }
}

#[test]
fn example_a_screen_that_mike_can_name_by_now_has_a_proven_answer() -> anyhow::Result<()> {
    let found = example(&open(
        "New MCP server found in .mcp.json: mike\n❯ 1. Use it\n2. No",
    ))
    .ok_or_else(|| anyhow::anyhow!("no example"))?;
    assert_eq!(found.target, "mcp_server_approval");
    assert_eq!(found.incumbent.as_deref(), Some("permission_prompt"));
    assert_eq!(found.writer, "code");
    Ok(())
}

#[test]
fn example_a_screen_that_nothing_names_stays_open() {
    assert!(example(&open("Enable auto mode?\n1. Yes\n2. No")).is_none());
}

#[test]
fn example_a_named_screen_teaches_only_while_its_sentence_is_hidden() -> anyhow::Result<()> {
    let named = |screen: &str| OpenScreen {
        signature: Some("mcp_server_approval".to_owned()),
        ..open(screen)
    };
    let found = example(&named("❯ 1. Use this server\n2. No"))
        .ok_or_else(|| anyhow::anyhow!("no example"))?;
    assert_eq!(
        (found.source.as_str(), found.target.as_str()),
        (HIDDEN_SIGNATURE, "mcp_server_approval")
    );
    assert_eq!(found.incumbent, None, "the rule read the hidden sentence");
    let shown = named("New MCP server found in .mcp.json: mike\n❯ 1. Use it\n2. No");
    assert_eq!(example(&shown), None);
    Ok(())
}

#[tokio::test]
async fn sync_teaches_from_a_screen_named_by_its_sentence_without_keeping_the_sentence()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = model_that_sees_a_permission_prompt().await;
    let overlay = typed_stub::overlay(&server.uri());
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let screen = "Accessing /srv/one\nNew MCP server found in .mcp.json: mike\n❯ 1. Use this server\n2. Continue without it";
    let named = named_key(&decider, screen, json!({})).await;
    assert_eq!(named.map(|one| one.key), Some("mcp_server_approval"));
    trace::settled(&persist).await;
    let requests = server.received_requests().await.unwrap_or_default();
    assert!(requests.is_empty(), "code names it, no model is asked");

    assert_eq!(sync(&persist).await?.added, 1);
    assert_eq!(sync(&persist).await?.written(), 0);
    let kept: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT e.source, e.target, d.state ->> 'screen_tail'
           FROM decisions.learning_evidence e
           JOIN decisions.decided_items d ON d.item_key = e.item_key
          WHERE e.point = $1",
    )
    .bind(POINT)
    .fetch_all(persist.pool())
    .await?;
    let [(source, target, tail)] = kept.as_slice() else {
        panic!("{kept:?}");
    };
    assert_eq!(
        (source.as_str(), target.as_str()),
        (HIDDEN_SIGNATURE, "mcp_server_approval")
    );
    assert!(!tail.contains("New MCP server"), "{tail}");
    persist.pool().close().await;
    db.cleanup().await
}

async fn model_that_sees_a_permission_prompt() -> MockServer {
    let server = MockServer::start().await;
    let answer = json!({
        "type": "choice",
        "choice": "permission_prompt",
        "probabilities": {"permission_prompt": 0.9}
    });
    let body = json!({
        "model": "small-1",
        "answers": {WHICH: answer},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.0}
    });
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn sync_teaches_the_name_of_a_screen_that_mike_once_had_to_ask_about() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let server = model_that_sees_a_permission_prompt().await;
    let overlay = typed_stub::overlay(&server.uri());
    let decider = Decider::with_mode(&persist, &overlay, POINT, DecisionMode::On);
    let in_folder = |folder: &str| {
        format!("Accessing {folder}\nNew MCP server found in .mcp.json: mike\n❯ 1. Use it\n2. No")
    };
    for folder in ["/srv/one", "/srv/two"] {
        ask_about(&decider, &in_folder(folder), json!({})).await;
    }
    trace::settled(&persist).await;

    assert_eq!(sync(&persist).await?.added, 1, "one screen, two folders");
    let learned: Vec<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT target, incumbent, whole_point FROM decisions.learning_evidence WHERE point = $1",
    )
    .bind(POINT)
    .fetch_all(persist.pool())
    .await?;
    let taught = (
        "mcp_server_approval".to_owned(),
        Some("permission_prompt".to_owned()),
        false,
    );
    assert_eq!(learned, [taught]);
    persist.pool().close().await;
    db.cleanup().await
}
