use serde_json::Value;

use super::splice::Splice;
use crate::conversation::ContinuedReply;
use crate::conversation::reply::message_has_thinking;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThinkingFence {
    reply_thinking: bool,
    last_thinking_message: Option<usize>,
}

impl ThinkingFence {
    pub fn of(body: &Value, reply: &ContinuedReply) -> Self {
        let last_thinking_message = body
            .get("messages")
            .and_then(Value::as_array)
            .and_then(|messages| messages.iter().rposition(message_has_thinking));
        Self {
            reply_thinking: reply.has_thinking(),
            last_thinking_message,
        }
    }

    pub fn any_thinking(&self) -> bool {
        self.reply_thinking || self.last_thinking_message.is_some()
    }

    pub fn is_before(&self, pointer: &str) -> bool {
        if self.reply_thinking {
            return true;
        }
        let Some(last) = self.last_thinking_message else {
            return false;
        };
        let mut tokens = pointer.split('/').skip(1);
        match tokens.next() {
            None | Some("system" | "tools") => true,
            Some("messages") => tokens
                .next()
                .and_then(|token| token.parse::<usize>().ok())
                .is_none_or(|idx| idx <= last),
            Some(_) => false,
        }
    }

    pub fn any_before(&self, splices: &[Splice]) -> bool {
        splices.iter().any(|splice| self.is_before(&splice.pointer))
    }
}
