use super::{JevVerdict, Shape, TurnFacts, try_decide};
use crate::llm::decisions::point::{Asked, Decider};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unjudged {
    NoAnswer,
    NeverFits,
}

impl Unjudged {
    pub(super) fn after(asked: &Asked) -> Self {
        if asked.never_fits {
            Self::NeverFits
        } else {
            Self::NoAnswer
        }
    }
}

pub async fn decide(
    decider: &Decider,
    facts: &TurnFacts<'_>,
    shape: Shape,
    threshold: f32,
) -> Option<JevVerdict> {
    try_decide(decider, facts, shape, threshold).await.ok()
}
