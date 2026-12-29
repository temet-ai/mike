use super::super::side_call_tests::knows_every_provider_and;
use super::*;
use crate::llm::model_ref::Provider;
use crate::llm::{LlmError, OpenRouterClient};
use crate::machine_state::{Capabilities, Capability};

const LOCAL: &str = "local/route-test";
const FALLBACK: &str = "google/route-test";

fn healthy() -> Capabilities {
    knows_every_provider_and(&[
        (Capability::LocalLlmEndpoint, true),
        (Capability::LocalLlmKey, true),
        (Capability::OpenRouterKey, true),
        (Capability::ClaudeCli, true),
    ])
}

fn chain(models: &[&str], capabilities: &Capabilities) -> SideCallChain {
    let models: Vec<String> = models.iter().map(|model| (*model).to_owned()).collect();
    SideCallChain::from_models(&models, capabilities, |model| {
        OpenRouterClient::new("sk-test".to_owned(), model.to_owned(), None, None).ok()
    })
    .with_max_fallback_calls_per_hour(60)
    .with_max_claude_calls_per_hour(12)
}

#[test]
fn side_call_route_healthy_local_model_runs_locally() {
    let route = chain(&[LOCAL, FALLBACK], &healthy()).call_route();
    assert_eq!(route.runs_on.as_deref(), Some(LOCAL));
    assert!(route.runs_locally);
    assert!(route.skipped.is_empty());
}

#[test]
fn side_call_route_open_breaker_names_the_skipped_model() -> anyhow::Result<()> {
    let failing = chain(&[LOCAL, FALLBACK], &healthy());
    let Some(local) = failing.links.first() else {
        anyhow::bail!("the chain has no local link");
    };
    SideCallChain::note_failure(local, &LlmError::Timeout);

    let route = chain(&[LOCAL, FALLBACK], &healthy()).call_route();

    assert_eq!(route.runs_on.as_deref(), Some(FALLBACK));
    assert!(!route.runs_locally);
    assert_eq!(route.fallback_limit, 60);
    assert_eq!(route.skipped.len(), 1);
    let skipped = &route.skipped[0];
    assert_eq!(skipped.model, LOCAL);
    assert!(skipped.since.is_some());
    assert!(
        skipped.reason.starts_with("paused until "),
        "{}",
        skipped.reason
    );
    assert!(
        skipped.reason.contains("LLM request timed out"),
        "{}",
        skipped.reason
    );
    Ok(())
}

#[test]
fn side_call_route_missing_capability_names_its_reason_and_start() {
    let mut capabilities = healthy();
    let endpoint = Capability::LocalLlmEndpoint;
    let since = Utc::now() - chrono::Duration::days(3);
    if let Some(state) = capabilities.rows.get_mut(endpoint.as_str()) {
        state.ok = false;
        state.detail = Some("unreachable: connect".to_owned());
        state.since = since;
    }
    let route = chain(&[LOCAL, FALLBACK], &capabilities).call_route();
    assert_eq!(route.runs_on.as_deref(), Some(FALLBACK));
    assert_eq!(
        route.skipped,
        [SkippedModel {
            position: 0,
            model: LOCAL.to_owned(),
            reason: "the local LLM: unreachable: connect".to_owned(),
            since: Some(since),
        }]
    );
}

#[test]
fn side_call_route_with_only_claude_left_uses_the_claude_limit() {
    let route = chain(&["claude/haiku"], &healthy()).call_route();
    assert_eq!(route.fallback_limit, 12);
    let none = chain(&[], &healthy()).call_route();
    assert_eq!((none.runs_on, none.fallback_limit), (None, 0));
}

#[test]
fn side_call_claude_limit_never_exceeds_the_fallback_limit() {
    let lowered = chain(&[FALLBACK], &healthy()).with_max_fallback_calls_per_hour(5);
    assert_eq!(lowered.fallback_limit_for(Provider::Claude), 5);
    assert_eq!(lowered.fallback_limit_for(Provider::OpenRouter), 5);
}

#[test]
fn side_call_route_refused_account_leaves_claude_out_with_the_reason() {
    let mut capabilities = healthy();
    let account = Capability::ClaudeAccount;
    let since = Utc::now() - chrono::Duration::hours(2);
    capabilities.rows.insert(
        account.as_str().to_owned(),
        crate::machine_state::CapabilityState {
            ok: false,
            detail: Some("HTTP 403: a payment is past due".to_owned()),
            checked_at: Utc::now(),
            since,
        },
    );
    let route = chain(&["claude/haiku", FALLBACK], &capabilities).call_route();
    assert_eq!(route.runs_on.as_deref(), Some(FALLBACK));
    assert_eq!(
        route.skipped,
        [SkippedModel {
            position: 0,
            model: "claude/haiku".to_owned(),
            reason: "the Claude account: HTTP 403: a payment is past due".to_owned(),
            since: Some(since),
        }]
    );
}
