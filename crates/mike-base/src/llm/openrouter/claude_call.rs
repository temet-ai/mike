use std::time::Instant;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::call::CallUsage;
use super::thread_call::{Answer, Ask};
use super::{LlmError, LlmRuntimeSettings, OpenRouterClient};
use crate::llm::claude::{self, ClaudeRequest, thread, thread::Thread};
use crate::llm::model_ref::{ModelRef, Provider};

struct Said {
    sent_body: Value,
    outcome: Result<Value, LlmError>,
}

impl OpenRouterClient {
    pub async fn attempt_claude_verdict<T: DeserializeOwned>(
        &self,
        model: &str,
        system: &str,
        user: &str,
        schema: &Value,
        live: Option<&LlmRuntimeSettings>,
    ) -> Result<(T, CallUsage), LlmError> {
        let started = Instant::now();
        let ask = Ask {
            system,
            user,
            schema,
            thread: None,
        };
        let client = self.shared_admitted(Provider::Claude).await?;
        let effort = live.map_or("", |s| s.reasoning_effort.as_str());
        let said = client
            .say(model, effort, &ask, (Thread::Unsaved, user))
            .await;
        client.finish_cli_verdict(started, &said.sent_body, said.outcome)
    }

    pub(super) async fn attempt_claude_in_thread<T: DeserializeOwned>(
        &self,
        ask: &Ask<'_>,
    ) -> Result<Answer<T>, LlmError> {
        self.admit_paid(Provider::Claude)?;
        let started = Instant::now();
        let target = ModelRef::parse(&self.inner.model);
        let settings = self.effective_settings();
        let effort = settings.as_ref().map_or("", |s| &s.reasoning_effort);
        let client = self.shared_admitted(Provider::Claude).await?;
        let (mut from, message) = match ask.continued() {
            Some(c) => (Thread::From(c.conversation), c.message),
            None => (Thread::New, ask.user),
        };
        let mut said = client
            .say(&target.model, effort, ask, (from, message))
            .await;
        if from != Thread::New && said.outcome.as_ref().is_err_and(thread::is_missing) {
            from = Thread::New;
            said = client
                .say(&target.model, effort, ask, (from, ask.user))
                .await;
        }
        let conversation = said
            .outcome
            .as_ref()
            .ok()
            .and_then(|payload| from.conversation(payload));
        let (value, usage) = client.finish_cli_verdict(started, &said.sent_body, said.outcome)?;
        Ok(Answer {
            value,
            usage,
            conversation,
        })
    }

    async fn say(
        &self,
        model: &str,
        reasoning_effort: &str,
        ask: &Ask<'_>,
        (thread, message): (Thread<'_>, &str),
    ) -> Said {
        let effort = claude::claude_effort(reasoning_effort).unwrap_or("none");
        let mut sent_body = self.cli_sent_body("claude", ask.system, message, effort);
        if let Thread::From(conversation) = thread {
            sent_body["continues"] = json!(conversation);
        }
        let request = ClaudeRequest {
            model,
            system: ask.system,
            user: message,
            schema: ask.schema,
            reasoning_effort,
            timeout: claude::DEFAULT_TIMEOUT,
            thread,
        };
        Said {
            outcome: claude::run(&claude::binary(), request).await,
            sent_body,
        }
    }
}
