use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use super::Message;
use crate::store::RequestStore;

const MAX_REPLIES: usize = 4096;
const MAX_REPLY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct HeldReplies {
    by_message: HashMap<String, Message>,
    order: VecDeque<String>,
    bytes: usize,
}

impl HeldReplies {
    pub fn get(&self, upstream_message_id: &str) -> Option<Message> {
        self.by_message.get(upstream_message_id).cloned()
    }

    pub fn put(&mut self, upstream_message_id: String, reply: Message) {
        let added = reply.get().len();
        match self.by_message.insert(upstream_message_id.clone(), reply) {
            Some(replaced) => self.bytes = self.bytes.saturating_sub(replaced.get().len()),
            None => self.order.push_back(upstream_message_id),
        }
        self.bytes += added;
        self.evict();
    }

    pub fn len(&self) -> usize {
        self.by_message.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_message.is_empty()
    }

    fn evict(&mut self) {
        while self.order.len() > MAX_REPLIES || self.bytes > MAX_REPLY_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(reply) = self.by_message.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(reply.get().len());
            }
        }
    }
}

impl RequestStore {
    pub fn remember_reply(&mut self, reply: &serde_json::Value) {
        let Some(message_id) = reply.get("id").and_then(serde_json::Value::as_str) else {
            return;
        };
        if let Ok(raw) = serde_json::value::to_raw_value(reply) {
            self.held_replies.put(message_id.to_owned(), Arc::from(raw));
        }
    }

    pub fn remember_reply_body(&mut self, response_body: &[u8]) {
        if let Ok(reply) = serde_json::from_slice::<serde_json::Value>(response_body) {
            self.remember_reply(&reply);
        }
    }
}

#[cfg(test)]
#[path = "replies_tests.rs"]
mod tests;
