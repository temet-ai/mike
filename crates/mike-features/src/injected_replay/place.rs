use serde_json::Value;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    previous_message_id: Option<String>,
    replies: u64,
}

impl Turn {
    pub fn of_a_whole_conversation(replies: u64) -> Self {
        Self {
            previous_message_id: None,
            replies,
        }
    }

    pub fn continued_by(last: Option<Self>, previous_message_id: &str) -> Option<Self> {
        let last = last?;
        if last.replies_before(previous_message_id).is_some() {
            return Some(last);
        }
        Some(Self {
            previous_message_id: Some(previous_message_id.to_owned()),
            replies: last.replies + 1,
        })
    }

    pub fn replies_before(&self, previous_message_id: &str) -> Option<u64> {
        (self.previous_message_id.as_deref() == Some(previous_message_id)).then_some(self.replies)
    }
}

#[derive(Default)]
pub struct History<'a> {
    replies: u64,
    last: Option<&'a RawValue>,
    place: Option<u64>,
}

impl<'a> History<'a> {
    pub fn answered_with(&mut self, reply: &'a RawValue) {
        self.replies += 1;
        self.last = Some(reply);
        self.place = None;
    }

    pub fn replies(&self) -> u64 {
        self.replies
    }

    pub fn place(&mut self) -> u64 {
        *self.place.get_or_insert_with(|| {
            let last = self
                .last
                .and_then(|reply| serde_json::from_str::<Value>(reply.get()).ok());
            after_replies(last.as_ref(), self.replies)
        })
    }
}

pub fn after_message(id: &str) -> u64 {
    short_hash(format!("message:{id}").as_bytes())
}

pub fn after_replies(last: Option<&Value>, count: u64) -> u64 {
    let mut said = format!("replies:{count}:");
    match last.and_then(|reply| reply.get("content")) {
        Some(Value::String(text)) => said.extend(text.split_whitespace()),
        Some(Value::Array(blocks)) => {
            for block in blocks {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => said.extend(text_in(block, "text").split_whitespace()),
                    Some("tool_use") => said.push_str(text_in(block, "id")),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    short_hash(said.as_bytes())
}

fn text_in<'v>(block: &'v Value, field: &str) -> &'v str {
    block.get(field).and_then(Value::as_str).unwrap_or_default()
}

pub fn identity_at(identity: u64, place: u64) -> u64 {
    short_hash(&[identity.to_be_bytes(), place.to_be_bytes()].concat())
}

pub fn short_hash(bytes: &[u8]) -> u64 {
    let digest = Sha256::digest(bytes);
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(first)
}
