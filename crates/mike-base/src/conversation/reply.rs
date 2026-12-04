use std::sync::{Arc, OnceLock};

use serde_json::Value;

use super::Message;
use crate::store::RequestStore;
use crate::store::models::ThreadLink;

#[derive(Debug, Clone, Default)]
pub struct ContinuedReply {
    raw: Option<Message>,
    parsed: OnceLock<Option<Value>>,
}

pub static NO_REPLY: ContinuedReply = ContinuedReply::none();

impl ContinuedReply {
    pub const fn none() -> Self {
        Self {
            raw: None,
            parsed: OnceLock::new(),
        }
    }

    pub fn from_message(raw: Message) -> Self {
        Self {
            raw: Some(raw),
            parsed: OnceLock::new(),
        }
    }

    pub fn from_value(reply: &Value) -> Self {
        serde_json::value::to_raw_value(reply)
            .map(|raw| Self::from_message(Arc::from(raw)))
            .unwrap_or_default()
    }

    pub fn is_known(&self) -> bool {
        self.raw.is_some()
    }

    pub fn value(&self) -> Option<&Value> {
        self.parsed
            .get_or_init(|| {
                self.raw
                    .as_ref()
                    .and_then(|raw| serde_json::from_str(raw.get()).ok())
            })
            .as_ref()
    }

    pub fn has_thinking(&self) -> bool {
        self.raw
            .as_ref()
            .is_some_and(|raw| raw.get().contains("thinking"))
            && self.value().is_some_and(message_has_thinking)
    }

    pub fn latest_assistant<'a>(&'a self, messages: &'a [Value]) -> Option<&'a Value> {
        if messages.iter().any(is_assistant) {
            return messages.iter().rev().find(|m| is_assistant(m));
        }
        self.value()
    }
}

pub fn is_assistant(message: &Value) -> bool {
    message.get("role").and_then(Value::as_str) == Some("assistant")
}

pub fn message_has_thinking(message: &Value) -> bool {
    message
        .get("content")
        .and_then(Value::as_array)
        .is_some_and(|blocks| {
            blocks.iter().any(|b| {
                matches!(
                    b.get("type").and_then(Value::as_str),
                    Some("thinking" | "redacted_thinking")
                )
            })
        })
}

impl RequestStore {
    pub fn continued_reply(&self, body: &[u8]) -> ContinuedReply {
        ThreadLink::from_body(body)
            .filter(ThreadLink::continues)
            .and_then(|link| link.previous_message_id)
            .and_then(|id| self.held_conversations.reply_for_message(&id))
            .map_or_else(ContinuedReply::none, ContinuedReply::from_message)
    }
}

#[cfg(test)]
#[path = "reply_tests.rs"]
mod tests;
