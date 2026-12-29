use chrono::{DateTime, Utc};

use crate::anthropic_cli::status::CliStatusDto;
use crate::llm::claude::account::{CHECK_ACTOR, HOLD, Refused};
use crate::llm::{LlmCallContext, LlmError, LlmRole, OpenRouterClient};
use crate::machine_state::{Capability, CapabilityRow};

const CHECK_MODEL: &str = "claude/haiku";

pub fn checking_client(base: &OpenRouterClient) -> Option<OpenRouterClient> {
    let client = base.with_model(CHECK_MODEL.to_owned()).ok()?;
    Some(
        client
            .with_role(LlmRole::SideCall)
            .with_call_context(LlmCallContext {
                actor: Some(CHECK_ACTOR),
                ..LlmCallContext::default()
            }),
    )
}

fn account_of(status: &CliStatusDto) -> Option<String> {
    let parts: Vec<&str> = [status.org_id.as_deref(), status.email.as_deref()]
        .into_iter()
        .flatten()
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn log_not_accepted(error: &LlmError) {
    tracing::info!(%error, "machine probe: the check of the refused Claude account did not succeed");
}

async fn try_again(client: &OpenRouterClient, status: &CliStatusDto, now: DateTime<Utc>) {
    if !status.installed || !status.logged_in {
        return;
    }
    let Some(retry) = HOLD.claim_retry(now, account_of(status).as_deref()) else {
        return;
    };
    if let Err(error) = client.check_claude_account(retry).await {
        log_not_accepted(&error);
    }
}

pub async fn claude_account_row(
    client: Option<&OpenRouterClient>,
    status: &CliStatusDto,
    now: DateTime<Utc>,
) -> CapabilityRow {
    if let Some(client) = client {
        try_again(client, status, now).await;
    }
    let refused = HOLD.current();
    CapabilityRow::new(
        Capability::ClaudeAccount,
        refused.is_none(),
        refused.as_ref().map(Refused::detail),
    )
}
