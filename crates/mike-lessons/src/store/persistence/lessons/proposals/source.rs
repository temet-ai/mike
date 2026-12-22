use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProposalSource {
    #[serde(rename = "verdict_id")]
    Verdict(i64),
    #[serde(rename = "interjection")]
    Interjection { id: i64, stage_role: String },
    #[serde(rename = "finish_check_turn_id")]
    FinishCheck(i64),
}

impl ProposalSource {
    pub fn id(&self) -> i64 {
        match self {
            Self::Verdict(id) | Self::Interjection { id, .. } | Self::FinishCheck(id) => *id,
        }
    }

    pub fn verdict_id(&self) -> Option<i64> {
        match self {
            Self::Verdict(id) => Some(*id),
            Self::Interjection { .. } | Self::FinishCheck(_) => None,
        }
    }

    pub fn interjection_id(&self) -> Option<i64> {
        match self {
            Self::Interjection { id, .. } => Some(*id),
            Self::Verdict(_) | Self::FinishCheck(_) => None,
        }
    }

    pub fn finish_check_turn_id(&self) -> Option<i64> {
        match self {
            Self::FinishCheck(turn_id) => Some(*turn_id),
            Self::Verdict(_) | Self::Interjection { .. } => None,
        }
    }

    pub fn waits_for_a_project(&self) -> bool {
        self.finish_check_turn_id().is_none()
    }

    pub fn stage_role(&self) -> Option<&str> {
        match self {
            Self::Interjection { stage_role, .. } => Some(stage_role),
            Self::Verdict(_) | Self::FinishCheck(_) => None,
        }
    }
}
