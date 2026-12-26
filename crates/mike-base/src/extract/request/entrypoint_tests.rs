use serde_json::json;

use super::*;

fn body(system: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "model": "claude",
        "messages": [{"role": "user", "content": "cc_entrypoint=sdk-cli; cc_version=9.9.9"}],
        "system": system,
    }))
    .unwrap_or_default()
}

#[test]
fn client_version_from_user_agent_then_cc_version() {
    let billing = json!([{"type": "text", "text": "x-anthropic-billing-header: cc_version=2.1.340.abc; cc_entrypoint=cli;"}]);
    let bytes = body(billing);
    let from_agent = client_facts(Some("claude-cli/2.1.337 (external, cli)"), Some(&bytes));
    assert_eq!(from_agent.client.as_deref(), Some(CLAUDE_CODE_CLIENT));
    assert_eq!(from_agent.client_version.as_deref(), Some("2.1.337"));
    assert_eq!(from_agent.entrypoint.as_deref(), Some("cli"));
    let from_system = client_facts(Some("curl/8.0"), Some(&bytes));
    assert_eq!(from_system.client.as_deref(), Some(CLAUDE_CODE_CLIENT));
    assert_eq!(from_system.client_version.as_deref(), Some("2.1.340.abc"));
}

#[test]
fn entrypoint_from_user_agent_reads_the_item_after_the_user_type() {
    assert_eq!(
        entrypoint_from_user_agent("claude-cli/2.1.337 (external, sdk-cli)").as_deref(),
        Some("sdk-cli")
    );
    for (agent, entrypoint) in [
        (
            "claude-cli/2.1.355 (external, sdk-cli, workload/cron)",
            "sdk-cli",
        ),
        (
            "claude-cli/2.1.355 (external, sdk-ts, agent-sdk/0.2.1)",
            "sdk-ts",
        ),
        (
            "claude-cli/2.1.355 (external, ask-kit-images)",
            "ask-kit-images",
        ),
    ] {
        assert_eq!(
            entrypoint_from_user_agent(agent).as_deref(),
            Some(entrypoint)
        );
    }
    assert_eq!(
        entrypoint_from_user_agent("claude-cli/2.1.337 (external)"),
        None
    );
    assert_eq!(entrypoint_from_user_agent("claude-cli/2.1.337"), None);
    assert_eq!(entrypoint_from_user_agent("curl/8.0 (x, cli)"), None);
    let from_agent = client_facts(Some("claude-cli/2.1.337 (external, sdk-ts)"), None);
    assert_eq!(from_agent.entrypoint.as_deref(), Some("sdk-ts"));
}

#[test]
fn is_scheduled_run_reads_the_workload_item_only() {
    assert!(is_scheduled_run(
        "claude-cli/2.1.355 (external, cli, workload/cron)"
    ));
    assert!(!is_scheduled_run("claude-cli/2.1.355 (external, cli)"));
    assert!(!is_scheduled_run("curl/8.0 (external, cli, workload/cron)"));
}

#[test]
fn client_facts_message_text_never_counts_as_system() {
    let bytes = body(json!("You are Claude Code."));
    assert_eq!(client_facts(None, Some(&bytes)), ClientFacts::default());
}

#[test]
fn client_facts_unparseable_body_without_agent_is_empty() {
    assert_eq!(
        client_facts(None, Some(b"not json")),
        ClientFacts::default()
    );
    assert_eq!(client_facts(None, None), ClientFacts::default());
}

#[test]
fn entrypoint_string_system_reads_sdk_value() {
    let parsed = json!({"system": "x-anthropic-billing-header: cc_entrypoint=sdk-ts;"});
    assert_eq!(entrypoint(&parsed).as_deref(), Some("sdk-ts"));
    assert_eq!(entrypoint(&json!({"system": []})), None);
}

#[test]
fn codex_user_agent_says_whether_a_person_types_into_it() {
    for (agent, version, entrypoint) in [
        (
            "codex-tui/0.179.0 (Arch Linux Rolling Release; x86_64) ghostty (codex-tui; 0.179.0)",
            "0.179.0",
            "cli",
        ),
        (
            "Codex Desktop/26.1209 (Mac OS 26.5.1; arm64)",
            "26.1209",
            "cli",
        ),
        (
            "codex_chatgpt_android_remote/0.179.0 (Arch Linux; x86_64)",
            "0.179.0",
            "cli",
        ),
        (
            "codex_exec/0.179.0 (Arch Linux Rolling Release; x86_64) unknown (codex_exec; 0.179.0)",
            "0.179.0",
            "sdk-codex_exec",
        ),
        (
            "codex_sdk_ts/0.180.0 (Mac OS 26.5.1; arm64)",
            "0.180.0",
            "sdk-codex_sdk_ts",
        ),
        (
            "mike_prompt_assistant/0.180.0 (Mac OS 26.5.1; arm64) unknown (mike_prompt_assistant; 0.1.0)",
            "0.180.0",
            "sdk-mike_prompt_assistant",
        ),
    ] {
        let facts = client_facts(Some(agent), None);
        assert_eq!(facts.client.as_deref(), Some(CODEX_CLIENT), "{agent}");
        assert_eq!(facts.client_version.as_deref(), Some(version), "{agent}");
        assert_eq!(facts.entrypoint.as_deref(), Some(entrypoint), "{agent}");
    }
}

#[test]
fn an_agent_that_only_looks_like_an_embedded_codex_is_not_codex() {
    for agent in [
        "Mozilla/5.0 (X11; Linux x86_64)",
        "claude-cli/2.1.290 (external, sdk-ts)",
        "curl/8.17.0",
        "tool/1.0 (Linux; x86_64) unknown (other; 1.0)",
    ] {
        assert!(codex_agent(agent).is_none(), "{agent}");
    }
}
