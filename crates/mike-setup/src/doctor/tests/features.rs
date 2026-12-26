use super::*;
use crate::doctor::observe_features::routes_codex;

fn warning(observed: &Observed, id: &str) -> anyhow::Result<Check> {
    let checks = evaluate(observed);
    let found = check(&checks, id)?.clone();
    assert_eq!(found.status, Status::Warn, "{}", found.detail);
    assert!(found.fix.is_some(), "{id} warns without a fix");
    Ok(found)
}

#[test]
fn scheduled_jobs_pass_and_name_the_checkout_only_jobs_that_stand_aside() -> anyhow::Result<()> {
    let checks = evaluate(&healthy());
    let jobs = check(&checks, "scheduled_jobs")?;
    assert_eq!(jobs.status, Status::Ok);
    assert!(jobs.detail.contains("4 of 5"), "{}", jobs.detail);
    assert!(jobs.detail.contains("lessons_commit"), "{}", jobs.detail);
    Ok(())
}

#[test]
fn scheduled_jobs_warn_with_a_fix_when_a_shipped_script_is_missing() -> anyhow::Result<()> {
    let mut observed = healthy();
    observed.features.jobs.runnable = 0;
    observed.features.jobs.missing = vec!["learning_promote", "usage_audit"];
    let jobs = warning(&observed, "scheduled_jobs")?;
    assert!(jobs.detail.contains("learning_promote"), "{}", jobs.detail);
    assert!(
        jobs.fix
            .is_some_and(|fix| fix.contains("share/mike/scripts")),
        "the fix names the package folder"
    );
    Ok(())
}

#[test]
fn worker_provider_warns_when_neither_claude_nor_a_key_is_available() -> anyhow::Result<()> {
    let mut observed = healthy();
    observed.features.worker_provider.claude_on_service_path = None;
    warning(&observed, "worker_provider")?;
    observed.features.worker_provider.openrouter_key_variable =
        Some("OPENROUTER_API_KEY".to_string());
    let checks = evaluate(&observed);
    assert_eq!(check(&checks, "worker_provider")?.status, Status::Ok);
    Ok(())
}

#[test]
fn codex_proxy_does_not_require_legacy_hooks() -> anyhow::Result<()> {
    let mut observed = healthy();
    let checks = evaluate(&observed);
    assert_eq!(check(&checks, "codex_proxy")?.status, Status::Ok);
    observed.features.codex.on_path = true;
    observed.features.codex.routed = true;
    let checks = evaluate(&observed);
    let proxy = check(&checks, "codex_proxy")?;
    assert_eq!(proxy.status, Status::Ok);
    assert!(proxy.detail.contains("Hooks are not required"));
    Ok(())
}

#[test]
fn codex_proxy_warns_when_codex_is_installed_but_not_routed() -> anyhow::Result<()> {
    let mut observed = healthy();
    observed.features.codex.on_path = true;
    let proxy = warning(&observed, "codex_proxy")?;
    assert!(proxy.detail.contains("not routed through mike"));
    assert!(proxy.fix.is_some_and(|fix| fix.contains("--route")));
    Ok(())
}

#[test]
fn only_a_top_level_mike_address_on_this_machine_routes_codex() {
    assert!(routes_codex(
        "openai_base_url = \"http://127.0.0.1:9987/codex\"\n[a]\nb = 1"
    ));
    for other in [
        "",
        "openai_base_url = \"https://api.openai.com/v1\"",
        "openai_base_url = \"http://10.0.0.7:9987/codex\"",
        "[profiles.a]\nopenai_base_url = \"http://127.0.0.1:9987/codex\"",
        "[broken",
    ] {
        assert!(!routes_codex(other), "{other}");
    }
}

#[test]
fn prompt_assistant_warns_when_the_toggle_is_on_and_the_service_is_silent() -> anyhow::Result<()> {
    let mut observed = healthy();
    observed.features.prompt_assistant.answering = false;
    let assistant = warning(&observed, "prompt_assistant")?;
    assert!(
        assistant.detail.contains("127.0.0.1:9985"),
        "{}",
        assistant.detail
    );
    observed.features.prompt_assistant.enabled = false;
    let checks = evaluate(&observed);
    assert_eq!(check(&checks, "prompt_assistant")?.status, Status::Ok);
    Ok(())
}
