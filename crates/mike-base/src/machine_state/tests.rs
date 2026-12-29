use chrono::Utc;

use super::*;

fn state(ok: bool) -> CapabilityState {
    let now = Utc::now();
    CapabilityState {
        ok,
        detail: None,
        checked_at: now,
        since: now,
    }
}

fn caps(rows: &[(Capability, bool)]) -> Capabilities {
    Capabilities::from_rows(
        rows.iter()
            .map(|(capability, ok)| (capability.as_str().to_owned(), state(*ok))),
    )
}

fn all_providers() -> Vec<(Capability, bool)> {
    Provider::ALL
        .into_iter()
        .map(|provider| (Capability::Provider(provider), true))
        .collect()
}

#[test]
fn can_run_with_no_rows_is_unknown() {
    let verdict = Capabilities::default().can_run(&ModelRef::parse("agy/gemini-low"));
    assert_eq!(verdict, Verdict::Unknown);
}

#[test]
fn can_run_agy_without_cli_is_no() {
    let mut rows = all_providers();
    rows.push((Capability::AgyCli, false));
    let verdict = caps(&rows).can_run(&ModelRef::parse("agy/gemini-low"));
    assert!(verdict.is_no(), "{verdict:?}");
}

#[test]
fn can_run_provider_build_does_not_know_is_no() {
    let rows = vec![
        (Capability::Provider(Provider::OpenRouter), true),
        (Capability::AgyCli, true),
    ];
    let verdict = caps(&rows).can_run(&ModelRef::parse("agy/gemini-low"));
    assert!(verdict.is_no(), "{verdict:?}");
}

#[test]
fn can_run_local_needs_endpoint_and_key() {
    let mut rows = all_providers();
    rows.push((Capability::LocalLlmEndpoint, true));
    rows.push((Capability::LocalLlmKey, false));
    assert!(caps(&rows).can_run(&ModelRef::parse("local/gemma")).is_no());
    rows.pop();
    rows.push((Capability::LocalLlmKey, true));
    assert_eq!(
        caps(&rows).can_run(&ModelRef::parse("local/gemma")),
        Verdict::Yes
    );
}

#[test]
fn can_run_openrouter_with_key_is_yes() {
    let mut rows = all_providers();
    rows.push((Capability::OpenRouterKey, true));
    assert_eq!(
        caps(&rows).can_run(&ModelRef::parse("deepseek/deepseek-v4")),
        Verdict::Yes
    );
}

#[test]
fn knows_without_capability_rows_is_false() {
    let none = Capabilities::default();
    for provider in Provider::ALL {
        assert!(!none.knows(provider), "{provider:?}");
    }
}

#[test]
fn can_run_claude_follows_the_account_and_treats_a_missing_row_as_accepted() {
    let claude = ModelRef::parse("claude/haiku");
    let mut rows = all_providers();
    rows.push((Capability::ClaudeCli, true));
    assert_eq!(caps(&rows).can_run(&claude), Verdict::Yes);
    assert_eq!(caps(&rows).claude_cli(), Verdict::Yes);
    rows.push((Capability::ClaudeAccount, false));
    rows.push((Capability::AgyCli, true));
    assert!(caps(&rows).can_run(&claude).is_no());
    assert!(caps(&rows).claude_cli().is_no());
    assert_eq!(
        caps(&rows).can_run(&ModelRef::parse("agy/gemini-low")),
        Verdict::Yes
    );
}

#[test]
fn capability_parse_round_trips_every_name() {
    for capability in Provider::ALL
        .into_iter()
        .map(Capability::Provider)
        .chain(Capability::PROBED)
    {
        assert_eq!(Capability::parse(capability.as_str()), Some(capability));
    }
}

#[test]
fn capabilities_deserialize_from_view_json() -> anyhow::Result<()> {
    let json = serde_json::json!({
        "cli:agy": {"ok": false, "detail": "not logged in",
                    "checked_at": "2026-12-07T10:00:00Z", "since": "2026-12-07T09:00:00Z"}
    });
    let parsed: Capabilities = serde_json::from_value(json)?;
    assert!(parsed.has(Capability::AgyCli).is_no());
    Ok(())
}
