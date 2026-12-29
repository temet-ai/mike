use std::time::Instant;

use chrono::Utc;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::call::CallUsage;
use super::{LlmError, LlmRuntimeSettings, OpenRouterClient};
use crate::llm::claude::account::{self, HOLD, Retry};
use crate::llm::claude::{self, ClaudeRequest};
use crate::llm::model_ref::{ModelRef, Provider};

struct CliRun {
    client: OpenRouterClient,
    started: Instant,
    sent_body: Value,
    outcome: Result<Value, LlmError>,
}

impl CliRun {
    fn finish<T: DeserializeOwned>(self) -> Result<(T, CallUsage), LlmError> {
        self.client
            .finish_cli_verdict(self.started, &self.sent_body, self.outcome)
    }
}

impl OpenRouterClient {
    pub(super) fn admit_claude_account(&self) -> Result<(), LlmError> {
        match self.admission_store() {
            Some(_) => HOLD.admit(),
            None => Ok(()),
        }
    }

    pub async fn attempt_claude_verdict<T: DeserializeOwned>(
        &self,
        model: &str,
        system: &str,
        user: &str,
        schema: &Value,
        live: Option<&LlmRuntimeSettings>,
    ) -> Result<(T, CallUsage), LlmError> {
        if let Some(store) = self
            .admission_store()
            .filter(|_| !self.inner.somebody_waits)
        {
            Box::pin(claude::plan_share::left_to_mike(&store, self.inner.role)).await?;
        }
        let request = ClaudeRequest {
            model,
            system,
            user,
            schema,
            reasoning_effort: live.map_or("", |s| s.reasoning_effort.as_str()),
            timeout: claude::DEFAULT_TIMEOUT,
        };
        let run = self.run_claude_cli(request).await?;
        if self.admission_store().is_some() {
            account::tell(HOLD.settle(&run.outcome, Utc::now()));
        }
        run.finish()
    }

    pub async fn check_claude_account(&self, retry: Retry) -> Result<(), LlmError> {
        let schema = json!({
            "type": "object",
            "properties": {"ok": {"type": "boolean"}},
            "required": ["ok"],
            "additionalProperties": false
        });
        let model = ModelRef::parse(&self.inner.model).model;
        let request = ClaudeRequest {
            model: &model,
            system: "Set ok to true.",
            user: "ok",
            schema: &schema,
            reasoning_effort: "",
            timeout: claude::DEFAULT_TIMEOUT,
        };
        let run = self.run_claude_cli(request).await?;
        account::tell(HOLD.settle_retry(retry, &run.outcome, Utc::now()));
        run.finish::<Value>().map(|_| ())
    }

    async fn run_claude_cli(&self, request: ClaudeRequest<'_>) -> Result<CliRun, LlmError> {
        let started = Instant::now();
        let sent_body = self.cli_sent_body(
            "claude",
            request.system,
            request.user,
            claude::claude_effort(request.reasoning_effort).unwrap_or("none"),
        );
        let client = self.shared_admitted(Provider::Claude).await?;
        let outcome = claude::run(&claude::binary(), request).await;
        Ok(CliRun {
            client,
            started,
            sent_body,
            outcome,
        })
    }
}
