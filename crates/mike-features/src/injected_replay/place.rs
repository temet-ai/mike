use serde_json::Value;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

pub struct History<'a> {
    first: Option<u64>,
    last: Option<&'a RawValue>,
    after_last: Option<Option<u64>>,
}

impl<'a> History<'a> {
    pub fn starting_with(first: Option<u64>) -> Self {
        Self {
            first,
            last: None,
            after_last: None,
        }
    }

    pub fn answered_with(&mut self, reply: &'a RawValue) {
        self.last = Some(reply);
        self.after_last = None;
    }

    pub fn after_reply(&mut self) -> Option<u64> {
        *self.after_last.get_or_insert_with(|| {
            self.last
                .and_then(|reply| serde_json::from_str::<Value>(reply.get()).ok())
                .as_ref()
                .and_then(after_reply)
        })
    }

    pub fn at(&mut self, index: usize) -> u64 {
        let (first, reply) = (self.first, self.after_reply());
        short_hash(format!("message {index}:{first:?}:{reply:?}").as_bytes())
    }
}

pub fn after_message(id: &str) -> u64 {
    short_hash(format!("message:{id}").as_bytes())
}

pub fn after_reply(reply: &Value) -> Option<u64> {
    let mut said = String::new();
    match reply.get("content")? {
        Value::String(text) => said.extend(text.split_whitespace()),
        Value::Array(blocks) => {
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
    (!said.is_empty()).then(|| short_hash(format!("reply:{said}").as_bytes()))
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
