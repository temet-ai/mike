use mike_base::bounded_map::BoundedMap;
use serde_json::Value;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

const LANES: usize = 4096;
const MESSAGES: usize = 16_384;

#[derive(Debug, PartialEq, Eq)]
pub enum Sent {
    WholeConversation {
        replies: u64,
    },
    Continuation {
        previous_message_id: String,
        replies: u64,
    },
}

pub struct ReplyCounts {
    latest_in_lane: BoundedMap<String, u64>,
    up_to_message: BoundedMap<String, u64>,
}

impl Default for ReplyCounts {
    fn default() -> Self {
        Self {
            latest_in_lane: BoundedMap::new(LANES),
            up_to_message: BoundedMap::new(MESSAGES),
        }
    }
}

impl ReplyCounts {
    pub fn note(&self, lane: &str, sent: Sent) {
        let lane = lane.to_owned();
        let replies = match sent {
            Sent::WholeConversation { replies } => Some(replies),
            Sent::Continuation {
                previous_message_id,
                replies,
            } => self
                .up_to(&previous_message_id)
                .or_else(|| Some(self.latest_in_lane.get(&lane)? + 1))
                .map(|up_to| {
                    self.up_to_message.insert(previous_message_id, up_to);
                    up_to + replies
                }),
        };
        match replies {
            Some(replies) => self.latest_in_lane.insert(lane, replies),
            None => {
                self.latest_in_lane.remove(&lane);
            }
        }
    }

    pub fn up_to(&self, message_id: &str) -> Option<u64> {
        self.up_to_message.get(&message_id.to_owned())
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
