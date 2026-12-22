use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProposalSource {
    #[serde(rename = "verdict_id")]
    Verdict(i64),
    #[serde(rename = "interjection")]
    Interjection { id: i64, stage_role: String },
}

impl ProposalSource {
    pub fn id(&self) -> i64 {
        match self {
            Self::Verdict(id) | Self::Interjection { id, .. } => *id,
        }
    }

    pub fn verdict_id(&self) -> Option<i64> {
        match self {
            Self::Verdict(id) => Some(*id),
            Self::Interjection { .. } => None,
        }
    }

    pub fn interjection_id(&self) -> Option<i64> {
        match self {
            Self::Verdict(_) => None,
            Self::Interjection { id, .. } => Some(*id),
        }
    }

    pub fn stage_role(&self) -> Option<&str> {
        match self {
            Self::Verdict(_) => None,
            Self::Interjection { stage_role, .. } => Some(stage_role),
        }
    }
}
