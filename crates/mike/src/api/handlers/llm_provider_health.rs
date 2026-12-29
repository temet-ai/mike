use super::llm_job_models::{enabled_job_models, jobs_on};
use super::*;
use crate::feature_toggles::FeatureToggles;
use crate::llm::agy::{self, AgyLogin};
use crate::llm::claude::account;
use crate::llm::codex::{self, CodexLogin};
use crate::llm::model_ref::Provider;
use crate::llm::provider::LlmProvider;

const KEY_FIX: &str = "Set MIKE_STEERER_OPENROUTER_API_KEY (or OPENROUTER_API_KEY) for the proxy, or add the key at /settings/integrations. To run without OpenRouter, set llm.provider to claude, codex or agy at /settings, or give the job a claude/, codex/ or agy/ model.";
const CLAUDE_MISSING_FIX: &str = "Install Claude Code on the machine that runs the proxy, or set MIKE_CLAUDE_CLI_BIN to its path, then run `claude auth status` there. No other provider is used in its place.";
const CLAUDE_SIGNED_OUT_FIX: &str = "Run `claude auth login` on the machine that runs the proxy, then check that `claude auth status` reports loggedIn true. No other provider is used in its place.";
const CODEX_MISSING_FIX: &str = "Install the Codex CLI on the machine that runs the proxy (the proxy's PATH must reach `codex`), then run `codex login status` there. No other provider is used in its place.";
const LOCAL_MISSING_FIX: &str = "Set llm.local.url at /settings to the base URL of the llama-server or Ollama instance (for example http://mac.local:8080/v1), or give the job a claude/, codex/ or OpenRouter model. No other provider is used in its place.";
const AGY_MISSING_FIX: &str = "Install the Antigravity CLI on the machine that runs the proxy (the proxy's PATH must reach `agy`), then run `agy usage` there. No other provider is used in its place.";
const AGY_SIGNED_OUT_FIX: &str = "Run `agy` once on the machine that runs the proxy and sign in, then check that `agy usage` lists the Gemini quota. No other provider is used in its place.";
const CODEX_SIGNED_OUT_FIX: &str = "Run `codex login` on the machine that runs the proxy, then check that `codex login status` reports a login. No other provider is used in its place.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderProblem {
    pub(crate) detail: String,
    pub(crate) fix: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderStatus {
    pub(crate) provider: LlmProvider,
    pub(crate) problems: Vec<ProviderProblem>,
}

impl ProviderStatus {
    #[cfg(test)]
    pub(crate) fn per_role() -> Self {
        Self {
            provider: LlmProvider::PerRole,
            problems: Vec::new(),
        }
    }

    pub(crate) fn heading(&self) -> String {
        format!("LLM provider: {}.", self.provider.label())
    }
}

fn problem(detail: impl Into<String>, fix: &str) -> Option<ProviderProblem> {
    Some(ProviderProblem {
        detail: detail.into(),
        fix: fix.to_owned(),
    })
}

fn openrouter_problem(state: &AppState) -> Option<ProviderProblem> {
    use secrecy::ExposeSecret;
    let configured = state
        .openrouter_key()
        .is_some_and(|key| !key.expose_secret().is_empty());
    if configured {
        return None;
    }
    crate::machine_probe::record_found(
        state,
        vec![crate::llm::openrouter::key_probe::KeyProbe::Missing.capability_row()],
    );
    problem("no OpenRouter API key is configured", KEY_FIX)
}

fn refused_account_problem() -> Option<ProviderProblem> {
    let refused = account::HOLD.current()?;
    problem(
        format!(
            "Claude has refused the account this machine is signed in with since {}. Claude's answer: {}",
            account::since_text(refused.since),
            refused.detail()
        ),
        &account::fix_on("the machine that runs mike"),
    )
}

async fn claude_problem(state: &AppState) -> Option<ProviderProblem> {
    let status = state
        .anthropic_cli
        .status_cache
        .get_or_refresh(&state.anthropic_cli.cli)
        .await;
    crate::machine_probe::record_found(state, vec![crate::machine_probe::claude_row(&status)]);
    if !status.installed {
        return problem(
            "the claude CLI is not installed or not on the proxy's PATH",
            CLAUDE_MISSING_FIX,
        );
    }
    if status.logged_in {
        return refused_account_problem();
    }
    let reason = status
        .error
        .unwrap_or_else(|| "`claude auth status` reports loggedIn false".to_owned());
    problem(
        format!("the machine's Claude Code login is missing: {reason}"),
        CLAUDE_SIGNED_OUT_FIX,
    )
}

async fn codex_problem(state: &AppState) -> Option<ProviderProblem> {
    let login = codex::login_status(codex::DEFAULT_BIN).await;
    crate::machine_probe::record_found(state, vec![crate::machine_probe::codex_row(&login)]);
    match login {
        CodexLogin::SignedIn(_) => None,
        CodexLogin::NotInstalled => problem(
            "the codex CLI is not installed or not on the proxy's PATH",
            CODEX_MISSING_FIX,
        ),
        CodexLogin::SignedOut(said) => problem(
            format!("the machine's Codex login is missing: {said}"),
            CODEX_SIGNED_OUT_FIX,
        ),
    }
}

async fn agy_problem(state: &AppState) -> Option<ProviderProblem> {
    let login = agy::login_status(agy::DEFAULT_BIN).await;
    crate::machine_probe::record_found(state, vec![crate::machine_probe::agy_row(&login)]);
    match login {
        AgyLogin::SignedIn(_) => None,
        AgyLogin::NotInstalled => problem(
            "the agy CLI is not installed or not on the proxy's PATH",
            AGY_MISSING_FIX,
        ),
        AgyLogin::SignedOut(said) => problem(
            format!("the machine's Antigravity login is missing: {said}"),
            AGY_SIGNED_OUT_FIX,
        ),
    }
}

fn local_problem(state: &AppState) -> Option<ProviderProblem> {
    if !state.in_force.settings().llm_local_url.trim().is_empty() {
        return None;
    }
    crate::machine_probe::record_found(state, vec![crate::machine_probe::local_url_missing_row()]);
    problem("llm.local.url is not set", LOCAL_MISSING_FIX)
}

pub(crate) async fn provider_problem(
    state: &AppState,
    provider: Provider,
) -> Option<ProviderProblem> {
    match provider {
        Provider::OpenRouter => openrouter_problem(state),
        Provider::Claude => claude_problem(state).await,
        Provider::Codex => codex_problem(state).await,
        Provider::Local => local_problem(state),
        Provider::Agy => agy_problem(state).await,
    }
}

pub(crate) async fn provider_status(state: &AppState, toggles: &FeatureToggles) -> ProviderStatus {
    let provider = state.in_force.settings().llm_provider.provider();
    let models = enabled_job_models(state, toggles).await;
    let mut problems = Vec::new();
    for used in Provider::ALL {
        let jobs = jobs_on(&models, used);
        if jobs.is_empty() {
            continue;
        }
        if let Some(found) = provider_problem(state, used).await {
            problems.push(ProviderProblem {
                detail: format!(
                    "LLM jobs on {} cannot run ({}): {}",
                    used.display_name(),
                    jobs.join(", "),
                    found.detail
                ),
                fix: found.fix,
            });
        }
    }
    ProviderStatus { provider, problems }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_role_status_names_the_per_role_mode_and_has_no_problem() {
        let status = ProviderStatus::per_role();
        assert!(
            status.heading().contains("per role"),
            "{}",
            status.heading()
        );
        assert!(status.problems.is_empty());
    }

    #[test]
    fn heading_names_the_provider() {
        let status = ProviderStatus {
            provider: LlmProvider::Claude,
            problems: Vec::new(),
        };
        assert!(status.heading().contains("Claude"), "{}", status.heading());
    }

    #[test]
    fn fix_lines_name_the_status_command_for_each_cli_provider() {
        assert!(CLAUDE_SIGNED_OUT_FIX.contains("claude auth status"));
        assert!(CLAUDE_MISSING_FIX.contains("claude auth status"));
        assert!(CODEX_SIGNED_OUT_FIX.contains("codex login status"));
        assert!(CODEX_MISSING_FIX.contains("codex login status"));
    }

    #[test]
    fn every_fix_line_says_no_other_provider_takes_over_for_cli_providers() {
        for fix in [
            CLAUDE_MISSING_FIX,
            CLAUDE_SIGNED_OUT_FIX,
            CODEX_MISSING_FIX,
            CODEX_SIGNED_OUT_FIX,
        ] {
            assert!(
                fix.contains("No other provider is used in its place"),
                "{fix}"
            );
        }
    }
}
