use serde::Serialize;

use super::EmbeddingConfig;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifiedRecord {
    pub record_id: i64,
    pub model: String,
    pub url: String,
    pub chunk_max_chars: usize,
    pub dim: usize,
}

impl VerifiedRecord {
    pub fn serves(&self, config: &EmbeddingConfig) -> bool {
        self.model == config.model
            && self.url == config.url
            && self.chunk_max_chars == config.chunk_max_chars
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RecordStatus {
    Unattached,
    Unchecked,
    Verified(VerifiedRecord),
    Stale(VerifiedRecord),
    OffRecord { reason: String },
}

impl RecordStatus {
    pub fn writes_vectors(&self) -> bool {
        matches!(self, Self::Unattached | Self::Verified(_))
    }

    pub fn blocked_reason(&self) -> Option<String> {
        match self {
            Self::Unattached | Self::Verified(_) => None,
            Self::Unchecked => Some("the model of record has not been checked yet".to_owned()),
            Self::Stale(record) => Some(format!(
                "the embedding settings changed since the model of record ({}) was checked",
                record.model
            )),
            Self::OffRecord { reason } => Some(reason.clone()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum GateState {
    #[default]
    Unattached,
    Unchecked,
    Verified(VerifiedRecord),
    OffRecord(String),
}

impl GateState {
    pub(super) fn status(&self, config: &EmbeddingConfig) -> RecordStatus {
        match self {
            Self::Unattached => RecordStatus::Unattached,
            Self::Unchecked => RecordStatus::Unchecked,
            Self::Verified(record) if record.serves(config) => {
                RecordStatus::Verified(record.clone())
            }
            Self::Verified(record) => RecordStatus::Stale(record.clone()),
            Self::OffRecord(reason) => RecordStatus::OffRecord {
                reason: reason.clone(),
            },
        }
    }
}
