use serde_json::{Value, json};

use super::questions::{CHECKED, DELIVERY, FINDS_FAULT, OWN_ERROR, REACTION, SHIPPED, Shape};
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::analysis::judge::{EvidenceQuality, JudgeLabel};
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;
use crate::store::persistence::operator_turns::projection::map_legacy_outcome;

pub const YES: f64 = 0.5;
pub const FAULT_AT: f64 = 0.4;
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
            "decided in code from the model's answers: label {}, reaction {}, delivery {}, confidence {:.2}",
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

fn share(asked: &Asked, key: &str, option: &str) -> f64 {
    match asked.answers.get(key) {
        Some(Answer::Choice {
            choice,
            probabilities,
            ..
        }) => probabilities
            .get(option)
            .copied()
            .unwrap_or(if choice == option { 1.0 } else { 0.0 }),
        _ => 0.0,
    }
}

fn reaction(asked: &Asked, has_next: bool) -> (Reaction, f64) {
    if !has_next {
        return (Reaction::NoResponse, 1.0);
    }
    let fault = p(asked, FINDS_FAULT).max(share(asked, REACTION, Reaction::Corrected.code()));
    reaction_from(asked, fault, FAULT_AT)
}

fn sure_of_its_side(fault: f64, corrected_at: f64) -> f64 {
    let (beyond, room) = if fault >= corrected_at {
        (fault - corrected_at, 1.0 - corrected_at)
    } else {
        (corrected_at - fault, corrected_at)
    };
    0.5 + 0.5 * beyond / room
}

fn reaction_from(asked: &Asked, fault: f64, corrected_at: f64) -> (Reaction, f64) {
    let sure = sure_of_its_side(fault, corrected_at);
    if fault >= corrected_at {
        return (Reaction::Corrected, sure);
    }
    let likeliest = [Reaction::Accepted, Reaction::Redirected, Reaction::Unclear]
        .map(|other| (other, share(asked, REACTION, other.code())))
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(Reaction::Unclear, |(reaction, _)| reaction);
    (likeliest, sure)
}

fn delivery(asked: &Asked) -> Option<(Delivery, f64)> {
    let (said, share) = asked.choice(DELIVERY)?;
    let shipped = p(asked, SHIPPED) >= YES;
    let delivery = [
        Delivery::Delivered,
        Delivery::Partial,
        Delivery::Question,
        Delivery::None,
    ]
    .into_iter()
    .find(|delivery| delivery.code() == said)?;
    Some(match delivery {
        Delivery::Delivered if shipped => (Delivery::Shipped, share.min(p(asked, SHIPPED))),
        other => (other, share),
    })
}

fn legacy(asked: &Asked, (delivery, share): (Delivery, f64)) -> (JudgeLabel, f64) {
    let error = p(asked, OWN_ERROR);
    if error >= YES {
        return (JudgeLabel::Corrected, error);
    }
    match delivery {
        Delivery::Shipped => (JudgeLabel::Shipped, share),
        Delivery::Delivered => (JudgeLabel::Accepted, share),
        Delivery::None => (JudgeLabel::Abandoned, share),
        _ => (JudgeLabel::Unknown, 1.0 - share.max(error)),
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

fn evidence(asked: &Asked, delivery: Delivery) -> EvidenceQuality {
    if p(asked, CHECKED) >= CHECKED_AT {
        EvidenceQuality::Verified
    } else if matches!(delivery, Delivery::Delivered | Delivery::Shipped) {
        EvidenceQuality::Asserted
    } else {
        EvidenceQuality::Absent
    }
}

fn two_axis(
    asked: &Asked,
    delivery: Delivery,
    (reaction, confidence): (Reaction, f64),
) -> Composed {
    Composed {
        label: label_of(reaction, delivery, p(asked, SHIPPED) >= YES),
        reaction,
        delivery,
        confidence,
        evidence: evidence(asked, delivery),
    }
}

pub fn with_correction_from(asked: &Asked, corrected: f64) -> Option<Composed> {
    let (delivery, _) = delivery(asked)?;
    let reaction = reaction_from(asked, corrected, YES);
    Some(two_axis(asked, delivery, reaction))
}

pub fn compose(asked: &Asked, shape: Shape) -> Option<Composed> {
    if asked.failed() {
        return None;
    }
    let delivered = delivery(asked)?;
    Some(match shape {
        Shape::Legacy => {
            let (label, confidence) = legacy(asked, delivered);
            Composed {
                label,
                reaction: Reaction::Unclear,
                delivery: delivered.0,
                confidence,
                evidence: evidence(asked, delivered.0),
            }
        }
        Shape::TwoAxis { has_next } => two_axis(asked, delivered.0, reaction(asked, has_next)),
    })
}
