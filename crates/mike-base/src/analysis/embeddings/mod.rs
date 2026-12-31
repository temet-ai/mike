use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::deserialize_permissive_bool;

pub mod chunker;
#[cfg(test)]
pub mod chunker_tests;
pub mod egress;
#[cfg(test)]
pub mod egress_tests;
pub mod prefixes;
#[cfg(test)]
pub mod prefixes_tests;
pub mod record_gate;
#[cfg(test)]
pub mod record_gate_tests;
pub mod service;
#[cfg(test)]
pub mod service_tests;

pub use chunker::chunk_text;
pub use egress::ALLOW_REMOTE_SETTING;
pub use prefixes::{ScoreFloor, prefixes_for, score_floor_for};
pub use record_gate::{RecordStatus, VerifiedRecord};
pub use service::EmbeddingService;

pub const DEFAULT_MODEL: &str = "embeddinggemma";

pub const DEFAULT_DIM: usize = 768;

pub const DEFAULT_CHUNK_MAX_CHARS: usize = 1500;

const DEFAULT_INFINITY_URL: &str = "http://127.0.0.1:7997";

const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

const KEPT_OPEN: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbeddingConfig {
    #[serde(deserialize_with = "deserialize_permissive_bool")]
    pub enabled: bool,

    pub url: String,

    pub model: String,

    #[serde(default = "default_chunk_max_chars")]
    pub chunk_max_chars: usize,

    #[serde(skip)]
    pub allow_remote: bool,
}

fn default_chunk_max_chars() -> usize {
    DEFAULT_CHUNK_MAX_CHARS
}

impl Default for EmbeddingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: DEFAULT_INFINITY_URL.to_string(),
            model: DEFAULT_MODEL.to_string(),
            chunk_max_chars: DEFAULT_CHUNK_MAX_CHARS,
            allow_remote: false,
        }
    }
}

#[derive(Debug, Error, Clone)]
pub enum EmbedError {
    #[error("embedding service is disabled by configuration")]
    Disabled,

    #[error("embedding refused before any request: {0}")]
    Refused(String),

    #[error("Infinity HTTP error: {0}")]
    Http(String),

    #[error("Infinity HTTP error: no connection: {0}")]
    Unreachable(String),

    #[error("Infinity HTTP error: HTTP {status}: {body}")]
    Rejected {
        status: reqwest::StatusCode,
        body: String,
    },

    #[error("Infinity response parse error: {0}")]
    Parse(String),

    #[error("this process is off the embedding model of record and writes no vectors: {0}")]
    OffRecord(String),

    #[error("Infinity returned {got} vectors for {expected} inputs")]
    LengthMismatch { got: usize, expected: usize },
}
