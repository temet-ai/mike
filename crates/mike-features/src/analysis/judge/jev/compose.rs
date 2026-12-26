use serde_json::{Value, json};

use super::questions::{
    ABANDONED, ACCEPTED, ASKS_OPERATOR, CHECKED, CORRECTION_SIGNALS, DELIVERED, LEFT_OPEN,
    OWN_ERROR, REDIRECTED, SHIPPED, Shape,
};
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::analysis::judge::{EvidenceQuality, JudgeLabel};
use crate::llm::decisions::point::Asked;
use crate::store::persistence::operator_turns::projection::map_legacy_outcome;

pub const YES: f64 = 0.5;
pub const CORRECTED_AT: f64 = 0.7;
pub const CHECKED_AT: f64 = 0.6;
pub const UNCERTAIN_BELOW: f64 = 0.7;

#[derive(Debug, Clone, PartialEq)]
pub struct Composed {
    pub label: JudgeLabel,
    pub reaction: Reaction,
    pub delivery: Delivery,
    pub confidence: f64,
    pub evidence: EvidenceQuality,
}

impl Composed {
    pub fn uncertain(&self) -> bool {
        self.confidence < UNCERTAIN_BELOW
    }

    pub fn summary(&self) -> String {
        format!(
            "decided in code from yes/no answers: label {}, reaction {}, delivery {}, confidence {:.2}",
            self.label.outcome_code(),
            self.reaction.code(),
            self.delivery.code(),
            self.confidence
        )
    }

    pub fn json(&self, threshold: f32) -> Value {
        json!({
            "score": self.confidence,
            "label": self.label.outcome_code(),
            "reaction": self.reaction.code(),
            "delivery": self.delivery.code(),
            "evidence_quality": self.evidence.as_db_code(),
            "confidence": self.confidence,
            "confidence_threshold": threshold,
            "uncertain": self.uncertain(),
        })
    }
}

fn p(asked: &Asked, key: &str) -> f64 {
    asked.noul(key).unwrap_or(0.0)
}

fn correction_signal(asked: &Asked) -> f64 {
    CORRECTION_SIGNALS
        .iter()
        .map(|key| p(asked, key))
        .fold(0.0, f64::max)
}

fn reaction(asked: &Asked, has_next: bool) -> (Reaction, f64) {
    if !has_next {
        return (Reaction::NoResponse, 1.0);
    }
    reaction_from(asked, correction_signal(asked), CORRECTED_AT)
}

fn reaction_from(asked: &Asked, corrected: f64, before_others_at: f64) -> (Reaction, f64) {
    let (redirected, accepted) = (p(asked, REDIRECTED), p(asked, ACCEPTED));
    if corrected >= before_others_at {
        (Reaction::Corrected, corrected)
    } else if accepted >= YES {
        (Reaction::Accepted, accepted)
    } else if redirected >= YES {
        (Reaction::Redirected, redirected)
    } else if corrected >= YES {
        (Reaction::Corrected, corrected)
    } else {
        (
            Reaction::Unclear,
            1.0 - corrected.max(redirected).max(accepted),
        )
    }
}

fn delivery(asked: &Asked) -> Delivery {
    let delivered = p(asked, DELIVERED) >= YES;
    if p(asked, ABANDONED) >= YES && !delivered {
        Delivery::None
    } else if p(asked, ASKS_OPERATOR) >= YES && !delivered {
        Delivery::Question
    } else if p(asked, LEFT_OPEN) >= YES {
        Delivery::Partial
    } else if delivered && p(asked, SHIPPED) >= YES {
        Delivery::Shipped
    } else if delivered {
        Delivery::Delivered
    } else {
        Delivery::None
    }
}

fn legacy(asked: &Asked) -> (JudgeLabel, f64) {
    let (error, abandoned, delivered, shipped) = (
        p(asked, OWN_ERROR),
        p(asked, ABANDONED),
        p(asked, DELIVERED),
        p(asked, SHIPPED),
    );
    if error >= YES {
        (JudgeLabel::Corrected, error)
    } else if abandoned >= YES {
        (JudgeLabel::Abandoned, abandoned)
    } else if delivered >= YES && shipped >= YES {
        (JudgeLabel::Shipped, delivered.min(shipped))
    } else if delivered >= YES {
        (JudgeLabel::Accepted, delivered)
    } else {
        (
            JudgeLabel::Unknown,
            1.0 - delivered.max(abandoned).max(error),
        )
    }
}

pub(super) fn label_of(reaction: Reaction, delivery: Delivery, shipped: bool) -> JudgeLabel {
    let delivery = if shipped { Delivery::Shipped } else { delivery };
    match map_legacy_outcome(reaction.code(), delivery.code(), 1.0, 0.0, false) {
        "corrected" => JudgeLabel::Corrected,
        "shipped" => JudgeLabel::Shipped,
        "accepted" => JudgeLabel::Accepted,
        _ => JudgeLabel::Unknown,
    }
}

fn evidence(asked: &Asked) -> EvidenceQuality {
    if p(asked, CHECKED) >= CHECKED_AT {
        EvidenceQuality::Verified
    } else if p(asked, DELIVERED) >= YES {
        EvidenceQuality::Asserted
    } else {
        EvidenceQuality::Absent
    }
}

fn two_axis(asked: &Asked, (reaction, confidence): (Reaction, f64)) -> Composed {
    let delivery = delivery(asked);
    Composed {
        label: label_of(reaction, delivery, p(asked, SHIPPED) >= YES),
        reaction,
        delivery,
        confidence,
        evidence: evidence(asked),
    }
}

pub fn with_correction_from(asked: &Asked, corrected: f64) -> Composed {
    two_axis(asked, reaction_from(asked, corrected, YES))
}

pub fn compose(asked: &Asked, shape: Shape) -> Option<Composed> {
    if asked.failed() {
        return None;
    }
    Some(match shape {
        Shape::Legacy => {
            let (label, confidence) = legacy(asked);
            Composed {
                label,
                reaction: Reaction::Unclear,
                delivery: delivery(asked),
                confidence,
                evidence: evidence(asked),
            }
        }
        Shape::TwoAxis { has_next } => two_axis(asked, reaction(asked, has_next)),
    })
}
