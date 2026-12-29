use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};

use super::account::{checking_client, claude_account_row};
use crate::anthropic_cli::status::CliStatusDto;
use crate::llm::claude::account::HOLD;
use crate::llm::claude::bin_env::{Exit, FakeClaude, REFUSED_403};
use crate::llm::limiter::{CallLimiter, LimiterLimits};
use crate::llm::{LlmError, OpenRouterClient};
use crate::machine_state::{Capability, CapabilityRow};

const ANSWER: &str =
    r#"{"type":"result","subtype":"success","is_error":false,"structured_output":{"ok":true}}"#;

fn signed_in(org: &str) -> CliStatusDto {
    CliStatusDto {
        installed: true,
        binary: "claude".to_owned(),
        version: None,
        logged_in: true,
        auth_method: None,
        email: Some("someone@example.com".to_owned()),
        org_id: Some(org.to_owned()),
        org_name: None,
        subscription_type: None,
        error: None,
    }
}

struct Probe {
    client: OpenRouterClient,
    cli: FakeClaude,
    began: DateTime<Utc>,
}

impl Probe {
    fn refused() -> anyhow::Result<Self> {
        let began = Utc::now();
        let base = OpenRouterClient::new_with_limiter(
            String::new(),
            "google/any".to_owned(),
            None,
            None,
            Arc::new(CallLimiter::with_limits(LimiterLimits::compiled_defaults())),
        )?;
        let refused = Err(LlmError::AccountRefused {
            status: 403,
            ran: true,
            message: "a payment is past due".to_owned(),
        });
        HOLD.settle(&refused, began);
        Ok(Self {
            client: checking_client(&base).ok_or_else(|| anyhow::anyhow!("no client"))?,
            cli: FakeClaude::failing(REFUSED_403)?,
            began,
        })
    }

    async fn pass(&self, status: &CliStatusDto, minutes: i64) -> CapabilityRow {
        let now = self.began + TimeDelta::minutes(minutes);
        claude_account_row(Some(&self.client), status, now).await
    }
}

#[tokio::test]
async fn the_probe_checks_a_refused_account_when_the_wait_is_over_and_records_the_answer()
-> anyhow::Result<()> {
    let probe = Probe::refused()?;
    let status = signed_in("org-a");
    let learned = probe.pass(&status, 0).await;
    assert_eq!(learned.capability, Capability::ClaudeAccount);
    assert!(!learned.ok);
    assert_eq!(
        learned.detail.as_deref(),
        Some("HTTP 403: a payment is past due")
    );
    assert!(!probe.pass(&status, 29).await.ok);
    assert_eq!(probe.cli.starts(), 0);

    assert!(!probe.pass(&status, 30).await.ok);
    assert!(!probe.pass(&status, 30).await.ok);
    assert_eq!(probe.cli.starts(), 1);

    probe.cli.reply(Exit::Success, ANSWER)?;
    let accepted = probe.pass(&status, 60).await;
    assert!(accepted.ok && accepted.detail.is_none(), "{accepted:?}");
    assert!(probe.pass(&status, 90).await.ok);
    assert_eq!(probe.cli.starts(), 2);
    Ok(())
}

#[tokio::test]
async fn the_probe_checks_at_once_when_another_account_is_signed_in_and_never_while_signed_out()
-> anyhow::Result<()> {
    let probe = Probe::refused()?;
    assert!(!probe.pass(&signed_in("org-a"), 0).await.ok);
    let signed_out = CliStatusDto {
        logged_in: false,
        ..signed_in("org-b")
    };
    assert!(!probe.pass(&signed_out, 45).await.ok);
    assert_eq!(probe.cli.starts(), 0);

    probe.cli.reply(Exit::Success, ANSWER)?;
    assert!(probe.pass(&signed_in("org-b"), 5).await.ok);
    assert_eq!(probe.cli.starts(), 1);
    Ok(())
}
