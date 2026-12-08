use crate::anthropic_cli::status::CliStatusDto;
use crate::llm::agy::AgyLogin;
use crate::llm::codex::CodexLogin;
use crate::machine_state::{Capability, CapabilityRow};

pub fn claude_row(status: &CliStatusDto) -> CapabilityRow {
    if !status.installed {
        return CapabilityRow::new(
            Capability::ClaudeCli,
            false,
            "claude CLI not installed".to_owned(),
        );
    }
    if status.logged_in {
        return CapabilityRow::new(Capability::ClaudeCli, true, status.version.clone());
    }
    let reason = status
        .error
        .clone()
        .unwrap_or_else(|| "claude auth status reports loggedIn false".to_owned());
    CapabilityRow::new(
        Capability::ClaudeCli,
        false,
        format!("signed out: {reason}"),
    )
}

pub fn codex_row(login: &CodexLogin) -> CapabilityRow {
    match login {
        CodexLogin::SignedIn(_) => CapabilityRow::new(Capability::CodexCli, true, None),
        CodexLogin::NotInstalled => CapabilityRow::new(
            Capability::CodexCli,
            false,
            "codex CLI not installed".to_owned(),
        ),
        CodexLogin::SignedOut(said) => {
            CapabilityRow::new(Capability::CodexCli, false, format!("signed out: {said}"))
        }
    }
}

pub fn agy_row(login: &AgyLogin) -> CapabilityRow {
    match login {
        AgyLogin::SignedIn(_) => CapabilityRow::new(Capability::AgyCli, true, None),
        AgyLogin::NotInstalled => CapabilityRow::new(
            Capability::AgyCli,
            false,
            "agy CLI not installed".to_owned(),
        ),
        AgyLogin::SignedOut(said) => {
            CapabilityRow::new(Capability::AgyCli, false, format!("signed out: {said}"))
        }
    }
}

pub fn local_url_missing_row() -> CapabilityRow {
    CapabilityRow::new(
        Capability::LocalLlmEndpoint,
        false,
        "no llm.local.url set".to_owned(),
    )
}
