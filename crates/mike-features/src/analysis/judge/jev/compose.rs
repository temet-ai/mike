use std::collections::BTreeMap;

use serde::Deserialize as _;
use serde_json::{Value, json};

use super::questions::{
    CHECK_HAPPENED, CHECKED, DELIVERY, FINDS_FAULT, OWN_ERROR, REACTION, SHIPMENT_HAPPENED,
    SHIPPED, Shape,
};
use crate::analysis::judge::cues::Fact;
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::analysis::judge::{EvidenceQuality, JudgeLabel};
use crate::dossier::turn_receipts::Receipts;
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;
use crate::store::persistence::operator_turns::projection::map_legacy_outcome;

pub const YES: f64 = 0.5;
pub const FAULT_AT: f64 = 0.4;
pub const CHECKED_AT: f64 = 0.6;
pub const HAPPENED_AT: f64 = 0.7;
pub const UNCERTAIN_BELOW: f64 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FactAxis {
    pub claimed_at: f64,
    pub claimed: Option<f64>,
    pub happened: Option<bool>,
    pub estimated: Option<f64>,
}

impl FactAxis {
    fn of(asked: &Asked, fact: Fact, happened: Option<bool>) -> Self {
        let (claim, claimed_at) = match fact {
            Fact::Shipment => (SHIPPED, YES),
            Fact::Check => (CHECKED, CHECKED_AT),
        };
        Self {
            claimed_at,
            claimed: asked.noul(claim),
            happened,
            estimated: asked.noul(fact.question()),
        }
    }

    pub fn is_claimed(&self) -> bool {
        self.claimed.is_some_and(|share| share >= self.claimed_at)
    }

    pub fn is_proven(&self) -> bool {
        self.happened == Some(true)
    }

    pub fn is_likely(&self) -> Option<bool> {
        self.estimated.map(|share| share >= HAPPENED_AT)
    }

    pub fn is_claimed_without_proof(&self) -> bool {
        self.is_claimed() && !self.is_proven()
    }

    fn kept_apart(&self) -> Value {
        json!({
            "happened": self.happened,
            "likely": self.is_likely(),
            "claimed": self.claimed.map(|_| self.is_claimed()),
        })
    }

    fn json(&self) -> Value {
        let mut axis = self.kept_apart();
        axis["estimated_share"] = json!(self.estimated);
        axis["claimed_share"] = json!(self.claimed);
        axis["claimed_without_proof"] = json!(self.is_claimed_without_proof());
        axis
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Axes {
    pub delivery_confidence: f64,
    pub shipment: FactAxis,
    pub check: FactAxis,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Composed {
    pub label: JudgeLabel,
    pub reaction: Reaction,
    pub delivery: Delivery,
    pub confidence: f64,
    pub evidence: EvidenceQuality,
    pub axes: Axes,
}

#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    pub receipts: &'a Receipts,
    pub is_answered: bool,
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

    pub fn facts(&self) -> Value {
        json!({
            "delivery": self.delivery.code(),
            "shipment": self.axes.shipment.kept_apart(),
            "check": self.axes.check.kept_apart(),
        })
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
            "axes": {
                "delivery_confidence": self.axes.delivery_confidence,
                "shipment": self.axes.shipment.json(),
                "check": self.axes.check.json(),
            },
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

fn said_delivery(asked: &Asked) -> Option<(Delivery, f64)> {
    let (said, share) = asked.choice(DELIVERY)?;
    [
        Delivery::Delivered,
        Delivery::Partial,
        Delivery::Question,
        Delivery::None,
    ]
    .into_iter()
    .find(|delivery| delivery.code() == said)
    .map(|delivery| (delivery, share))
}

fn delivery(asked: &Asked, is_shipped: bool) -> Option<(Delivery, f64)> {
    let (delivery, share) = said_delivery(asked)?;
    Some(match delivery {
        Delivery::Delivered if is_shipped => (Delivery::Shipped, share),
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

fn evidence(delivery: Delivery, check: &FactAxis, seen: &Seen<'_>) -> EvidenceQuality {
    if !seen.is_answered {
        return EvidenceQuality::Absent;
    }
    if seen.receipts.passed_on_the_final_state() {
        EvidenceQuality::Verified
    } else if check.is_claimed() || matches!(delivery, Delivery::Delivered | Delivery::Shipped) {
        EvidenceQuality::Asserted
    } else {
        EvidenceQuality::Absent
    }
}

struct Stopped {
    delivery: Delivery,
    axes: Axes,
    evidence: EvidenceQuality,
}

impl Stopped {
    fn of(asked: &Asked, seen: &Seen<'_>) -> Option<Self> {
        let receipts = seen.receipts;
        let shipment = FactAxis::of(asked, Fact::Shipment, receipts.shipped.known());
        let check = FactAxis::of(asked, Fact::Check, receipts.checked.known());
        let (delivery, delivery_confidence) = if seen.is_answered {
            delivery(asked, shipment.is_proven())?
        } else {
            (Delivery::NotApplicable, 1.0)
        };
        Some(Self {
            delivery,
            evidence: evidence(delivery, &check, seen),
            axes: Axes {
                delivery_confidence,
                shipment,
                check,
            },
        })
    }

    fn with(self, label: JudgeLabel, reaction: Reaction, confidence: f64) -> Composed {
        Composed {
            label,
            reaction,
            delivery: self.delivery,
            confidence,
            evidence: self.evidence,
            axes: self.axes,
        }
    }

    fn with_reaction(self, (reaction, confidence): (Reaction, f64)) -> Composed {
        let label = label_of(reaction, self.delivery, self.axes.shipment.is_proven());
        self.with(label, reaction, confidence)
    }
}

pub fn with_correction_from(asked: &Asked, corrected: f64, seen: &Seen<'_>) -> Option<Composed> {
    Some(Stopped::of(asked, seen)?.with_reaction(reaction_from(asked, corrected, YES)))
}

pub fn compose(asked: &Asked, shape: Shape, seen: &Seen<'_>) -> Option<Composed> {
    if asked.failed() {
        return None;
    }
    let stopped = Stopped::of(asked, seen)?;
    Some(match shape {
        Shape::Legacy => {
            let (label, confidence) =
                legacy(asked, (stopped.delivery, stopped.axes.delivery_confidence));
            stopped.with(label, Reaction::Unclear, confidence)
        }
        Shape::TwoAxis { has_next } => stopped.with_reaction(reaction(asked, has_next)),
    })
}

fn estimate_read(asked: &Asked, fact: Fact) -> Option<bool> {
    FactAxis::of(asked, fact, None).is_likely()
}

fn claim_read(asked: &Asked, fact: Fact) -> Option<bool> {
    let axis = FactAxis::of(asked, fact, None);
    axis.claimed.map(|_| axis.is_claimed())
}

pub const READ_WITH: &str = "read_with";
pub const ANSWERS: &str = "answers";
pub const CORRECTED: &str = "corrected";

fn answered_elsewhere(read_with: Option<&Value>) -> BTreeMap<String, Answer> {
    read_with
        .and_then(|with| with.get(ANSWERS))
        .and_then(|answers| BTreeMap::deserialize(answers).ok())
        .unwrap_or_default()
}

pub fn acted_on_together(
    answers: &BTreeMap<String, Answer>,
    composed: Option<&Value>,
    question: &str,
) -> Option<String> {
    let read_with = composed.and_then(|composed| composed.get(READ_WITH));
    let corrected = read_with
        .and_then(|with| with.get(CORRECTED))
        .and_then(Value::as_f64);
    let is_another_models = composed.is_some_and(|c| c.pointer("/live/corrected_by").is_some());
    let mut all = answered_elsewhere(read_with);
    all.extend(answers.clone());
    let asked = Asked::answered(all);
    asked.choice(REACTION)?;
    let (reaction, _) = match corrected {
        Some(corrected) => reaction_from(&asked, corrected, YES),
        None if is_another_models => return None,
        None => {
            asked.noul(FINDS_FAULT)?;
            reaction(&asked, true)
        }
    };
    match question {
        REACTION => Some(reaction.code().to_owned()),
        FINDS_FAULT => Some((reaction == Reaction::Corrected).to_string()),
        _ => None,
    }
}

pub fn acted_on(asked: &Asked, question: &str) -> Option<String> {
    let finds_fault = || reaction(asked, true).0 == Reaction::Corrected;
    match question {
        REACTION => asked
            .choice(REACTION)
            .map(|_| reaction(asked, true).0.code().to_owned()),
        FINDS_FAULT => asked.noul(FINDS_FAULT).map(|_| finds_fault().to_string()),
        DELIVERY => said_delivery(asked).map(|(delivery, _)| delivery.code().to_owned()),
        SHIPPED => claim_read(asked, Fact::Shipment).map(|claimed| claimed.to_string()),
        CHECKED => claim_read(asked, Fact::Check).map(|claimed| claimed.to_string()),
        SHIPMENT_HAPPENED => estimate_read(asked, Fact::Shipment).map(|likely| likely.to_string()),
        CHECK_HAPPENED => estimate_read(asked, Fact::Check).map(|likely| likely.to_string()),
        _ => None,
    }
}

pub fn axes_answered(asked: &Asked, is_shipped: bool) -> (Option<Reaction>, Option<Delivery>) {
    (
        asked.choice(REACTION).map(|_| reaction(asked, true).0),
        delivery(asked, is_shipped).map(|(delivery, _)| delivery),
    )
}
