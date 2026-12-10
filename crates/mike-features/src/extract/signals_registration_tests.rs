use axum::http::request::Parts;
use bytes::Bytes;
use serde_json::json;

use super::RequestSignals;
use crate::state::AppState;
use crate::store::persistence::project_state::is_transient_folder;

const HOME_INSTRUCTIONS: &str = "Contents of /home/u/.claude/CLAUDE.md (project instructions, checked into the codebase):\n\nkeep it short\n\nContents of /home/u/.claude/rules/style.md (project instructions, checked into the codebase):\n\nplain words";

fn parts() -> anyhow::Result<Parts> {
    let (parts, ()) = axum::http::Request::builder()
        .method("POST")
        .uri("https://api.anthropic.com/v1/messages")
        .header("x-claude-code-session-id", uuid::Uuid::new_v4().to_string())
        .body(())?
        .into_parts();
    Ok(parts)
}

async fn signals_for(system: &str) -> anyhow::Result<RequestSignals> {
    let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    let body = json!({
        "model": "claude-haiku-4-5",
        "system": [{"type": "text", "text": system}],
        "messages": [{"role": "user", "content": "quota"}],
    });
    let bytes = Bytes::from(serde_json::to_vec(&body)?);
    RequestSignals::from_parts_and_body(&parts()?, &bytes, &state)
        .await
        .map_err(|miss| anyhow::anyhow!("no session: {miss:?}"))
}

#[tokio::test]
async fn passive_registration_uses_working_directory_not_contents_of_root() -> anyhow::Result<()> {
    let without_directory = signals_for(HOME_INSTRUCTIONS).await?;
    assert_eq!(
        without_directory.cwd, "/home/u",
        "the Contents-of guess still names the home folder for display"
    );
    assert_eq!(
        without_directory.working_directory, "",
        "a request that names no working directory registers nothing passively"
    );

    let transient = "/home/u/.local/state/ask-kit/code/x/warm/cwd";
    let with_directory = signals_for(&format!(
        "{HOME_INSTRUCTIONS}\n\n<env>\nPrimary working directory: {transient}\n</env>"
    ))
    .await?;
    assert_eq!(with_directory.working_directory, transient);
    assert!(
        is_transient_folder(&with_directory.working_directory),
        "a transient working directory is placed in no location"
    );
    Ok(())
}
