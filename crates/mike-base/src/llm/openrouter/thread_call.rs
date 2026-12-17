use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{CallUsage, LlmError, OpenRouterClient};
use crate::llm::claude::{claude_effort, thread::Conversation};
use crate::llm::model_ref::{ModelRef, Provider};

#[derive(Debug, Clone, Copy)]
pub struct Continued<'a> {
    pub conversation: &'a str,
    pub message: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct Threaded<'a> {
    pub continued: Option<Continued<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    pub system: &'a str,
    pub user: &'a str,
    pub schema: &'a Value,
    pub thread: Option<Threaded<'a>>,
}

#[derive(Debug, Clone)]
pub struct Answer<T> {
    pub value: T,
    pub usage: CallUsage,
    pub conversation: Option<Conversation>,
}

impl<'a> Ask<'a> {
    pub fn continued(&self) -> Option<Continued<'a>> {
        self.thread.and_then(|thread| thread.continued)
    }

    pub fn from_the_start(self) -> Self {
        Self {
            thread: self.thread.map(|_| Threaded { continued: None }),
            ..self
        }
    }
}

impl OpenRouterClient {
    pub fn conversation_model(&self) -> Option<String> {
        let client = self.provider_routed();
        if ModelRef::parse(&client.inner.model).provider != Provider::Claude {
            return None;
        }
        let settings = client.effective_settings();
        let effort = settings.as_ref().map_or("", |s| &s.reasoning_effort);
        let effort = claude_effort(effort).unwrap_or("none");
        Some(format!("{}, effort {effort}", client.inner.model))
    }

    pub async fn verdict_in_thread<T: DeserializeOwned>(
        &self,
        system: &str,
        full: &str,
        continued: Option<Continued<'_>>,
        schema: &Value,
    ) -> Result<Answer<T>, LlmError> {
        let thread = self.conversation_model().map(|_| Threaded { continued });
        self.answer(Ask {
            system,
            user: full,
            schema,
            thread,
        })
        .await
    }

    pub(super) async fn attempt<T: DeserializeOwned>(
        &self,
        ask: &Ask<'_>,
    ) -> Result<Answer<T>, LlmError> {
        if ask.thread.is_some() {
            return self.attempt_claude_in_thread(ask).await;
        }
        let (value, usage) = self
            .attempt_verdict(ask.system, ask.user, ask.schema)
            .await?;
        Ok(Answer {
            value,
            usage,
            conversation: None,
        })
    }
}
