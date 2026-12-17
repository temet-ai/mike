use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{LlmError, transport};

const FOLDER: &str = "claude-threads";
const MISSING: &str = "No conversation found";
const LONG_CACHE_SECS: i64 = 3_600;
const SHORT_CACHE_SECS: i64 = 300;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Thread<'a> {
    #[default]
    Unsaved,
    New,
    From(&'a str),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub forked_from: Option<String>,
    pub machine: Option<Uuid>,
    pub answered_at: DateTime<Utc>,
    pub cached_secs: i64,
    pub tokens: i64,
}

impl Thread<'_> {
    pub fn args(self) -> Vec<String> {
        let args: &[&str] = match self {
            Self::Unsaved => &["--no-session-persistence"],
            Self::New => &[],
            Self::From(id) => &["--resume", id, "--fork-session"],
        };
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    pub fn folder(self, temporary: &Path) -> Result<PathBuf, LlmError> {
        if self == Self::Unsaved {
            return Ok(temporary.to_path_buf());
        }
        let folder = crate::machine_identity::default_state_dir()
            .map_err(|e| transport(format!("claude conversations folder: {e}")))?
            .join(FOLDER);
        std::fs::create_dir_all(&folder)
            .map_err(|e| transport(format!("claude conversations folder: {e}")))?;
        Ok(folder)
    }

    pub fn conversation(self, payload: &Value) -> Option<Conversation> {
        let forked_from = match self {
            Self::Unsaved => return None,
            Self::New => None,
            Self::From(id) => Some(id.to_owned()),
        };
        let count = |path: &str| payload.pointer(path).and_then(Value::as_i64).unwrap_or(0);
        let cached_secs = if count("/usage/cache_creation/ephemeral_1h_input_tokens") > 0 {
            LONG_CACHE_SECS
        } else {
            SHORT_CACHE_SECS
        };
        Some(Conversation {
            id: payload.get("id")?.as_str()?.to_owned(),
            forked_from,
            machine: crate::scoped_work::execution::current().map(|i| i.claim.executor.machine),
            answered_at: Utc::now(),
            cached_secs,
            tokens: count("/usage/prompt_tokens") + count("/usage/completion_tokens"),
        })
    }
}

pub fn is_missing(error: &LlmError) -> bool {
    matches!(error, LlmError::Transport(message) if message.contains(MISSING))
}
