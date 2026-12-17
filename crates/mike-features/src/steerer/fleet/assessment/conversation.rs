use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::llm::claude::thread::Conversation;

pub const MAX_TOKENS: i64 = 24_000;
const CHARS_PER_TOKEN: i64 = 3;
const LONG_CACHE_SECS: i64 = 3_600;
const PROVIDER: &str = "claude";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub rubric: String,
    pub version: i32,
    pub asks_through: Option<i64>,
    #[serde(flatten)]
    pub last: Conversation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Started {
    First,
    OtherMachine,
    OtherModel,
    OtherPrompt,
    TooOld,
    TooLong,
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Written {
    Unsaved,
    Continued,
    Started(Started),
}

#[derive(Debug, Clone)]
pub struct Binding {
    pub machine: Uuid,
    pub model: String,
    pub prompt: String,
    pub rubric: String,
}

pub fn prompt_hash(system: &str, schema: &serde_json::Value) -> String {
    let mut hash = Sha256::new();
    hash.update(system.as_bytes());
    hash.update([0]);
    hash.update(schema.to_string().as_bytes());
    hex::encode(&hash.finalize()[..12])
}

fn fresh_for(cached_secs: i64) -> Duration {
    if cached_secs >= LONG_CACHE_SECS {
        Duration::minutes(55)
    } else {
        Duration::minutes(4)
    }
}

impl Binding {
    pub fn kept(&self, last: Conversation, version: i32, asks_through: Option<i64>) -> Kept {
        Kept {
            provider: PROVIDER.to_owned(),
            model: self.model.clone(),
            prompt: self.prompt.clone(),
            rubric: self.rubric.clone(),
            version,
            asks_through,
            last,
        }
    }

    pub fn may_continue(
        &self,
        kept: Option<&Kept>,
        message: &str,
        now: DateTime<Utc>,
    ) -> Result<(), Started> {
        let kept = kept.ok_or(Started::First)?;
        if kept.last.machine != Some(self.machine) {
            return Err(Started::OtherMachine);
        }
        if kept.provider != PROVIDER || kept.model != self.model {
            return Err(Started::OtherModel);
        }
        if kept.prompt != self.prompt || kept.rubric != self.rubric {
            return Err(Started::OtherPrompt);
        }
        if now - kept.last.answered_at > fresh_for(kept.last.cached_secs) {
            return Err(Started::TooOld);
        }
        let added = i64::try_from(message.chars().count()).unwrap_or(i64::MAX);
        let added = added / CHARS_PER_TOKEN + i64::from(added % CHARS_PER_TOKEN > 0);
        if kept.last.tokens.saturating_add(added) > MAX_TOKENS {
            return Err(Started::TooLong);
        }
        Ok(())
    }
}
