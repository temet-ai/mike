use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::launch::herdr::prompt::blocked_jev::ask_about;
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
