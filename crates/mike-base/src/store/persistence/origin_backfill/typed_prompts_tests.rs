use super::{StoredRequest, origin_today, relabelled};
use serde_json::json;

const MAIN: &str = "You are Claude Code, Anthropic's official CLI for Claude.\n\
     You are an agent working with the user toward their goals.";
const REVIEWER: &str = "You are Claude Code, Anthropic's official CLI for Claude.\n\
     You are a reviewer. Read the diff.";

fn body(system: &str) -> serde_json::Value {
    json!({
        "max_tokens": 32000,
        "system": [{"type": "text", "text": system}],
        "messages": [
            {"role": "user", "content": "one"},
            {"role": "assistant", "content": "two"},
            {"role": "user", "content": "three"},
        ],
    })
}

fn stored(turn_type: &str, human_prompt: &str) -> StoredRequest {
    StoredRequest {
        request_id: 7,
        session_id: 3,
        created_at: chrono::DateTime::UNIX_EPOCH,
        is_tool_loop: turn_type == "tool_loop",
        human_prompt: human_prompt.to_string(),
        last_user_message: human_prompt.to_string(),
        turn_type: turn_type.to_string(),
        user_agent: None,
        envelope: None,
        messages_apart: false,
    }
}

#[test]
fn origin_today_main_agents_prompt_is_primary() {
    let origin = origin_today(&body(MAIN), "user_prompt", None);
    assert_eq!(origin.as_deref(), Some("primary"));
}

#[test]
fn origin_today_another_agents_prompt_stays_as_stored() {
    assert_eq!(origin_today(&body(REVIEWER), "user_prompt", None), None);
}

#[test]
fn origin_today_sessions_own_persona_is_primary() {
    let origin = origin_today(&body(REVIEWER), "user_prompt", Some("reviewer"));
    assert_eq!(origin.as_deref(), Some("primary"));
}

#[test]
fn origin_today_request_marked_a_subagents_by_claude_code_stays_as_stored() {
    let system = format!("x-anthropic-billing-header: cc_is_subagent=true\n{MAIN}");
    assert_eq!(origin_today(&body(&system), "user_prompt", None), None);
}

#[test]
fn origin_today_body_without_system_prompt_stays_as_stored() {
    assert_eq!(
        origin_today(&json!({"messages": []}), "user_prompt", None),
        None
    );
}

#[test]
fn relabelled_typed_prompt_is_the_operators_and_opens_a_turn() {
    let prompt = relabelled(&stored("user_prompt", "make it denser"), "primary".into());
    assert_eq!(prompt.new_author, Some("operator"));
    assert_eq!(prompt.opened_by, Some("operator"));
}

#[test]
fn relabelled_mail_opens_no_operator_turn() {
    let mail = "<task-notification>done</task-notification>";
    let prompt = relabelled(&stored("user_prompt", mail), "primary".into());
    assert_eq!(prompt.new_author, Some("harness"));
    assert_ne!(prompt.opened_by, Some("operator"));
}

#[test]
fn relabelled_tool_loop_request_opens_no_turn() {
    let prompt = relabelled(&stored("tool_loop", ""), "primary".into());
    assert_eq!(prompt.opened_by, None);
}
