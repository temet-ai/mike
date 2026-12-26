use serde_json::{Value, json};

use super::questions::{CORRECTS, KIND, KINDS};
use crate::dossier::asking::Asking;
use crate::llm::decisions::point::Asked;

pub const CORRECTION_AT: f64 = 0.5;
pub const CLARIFICATION_AT: f64 = 0.2;

#[derive(Debug, Clone, PartialEq)]
pub struct Classified {
    pub kind: &'static str,
    pub probability: f64,
}

impl Classified {
    pub fn json(&self) -> Value {
        let right = if self.kind == "correction" {
            self.probability
        } else {
            1.0 - self.probability
        };
        json!({
            "score": right,
            "kind": self.kind,
            "probability": self.probability,
            "correction_at": CORRECTION_AT,
            "clarification_at": CLARIFICATION_AT,
        })
    }
}

pub fn compose(asked: &Asked) -> Option<Classified> {
    if asked.failed() {
        return None;
    }
    let probability = asked.noul(CORRECTS)?;
    let kind = if probability >= CORRECTION_AT {
        "correction"
    } else if probability <= CLARIFICATION_AT {
        "clarification"
    } else {
        return None;
    };
    Some(Classified { kind, probability })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InterjectionKind {
    pub code: &'static str,
    pub probability: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub ask: Option<Classified>,
    pub interjection: Option<InterjectionKind>,
    pub nobody_answers: bool,
}

impl Reading {
    pub fn of(asked: &Asked) -> Self {
        Self {
            ask: compose(asked),
            interjection: compose_kind(asked),
            nobody_answers: Asking::of(asked) == Asking::Nobody,
        }
    }

    pub fn applied(&self) -> &'static str {
        match (&self.ask, self.interjection) {
            (Some(ask), _) if ask.kind == "correction" => "warned",
            (None, None) => "none",
            _ => "passed",
        }
    }

    pub fn json(&self, asked: &Asked) -> Value {
        let mut composed = self.ask.as_ref().map_or_else(
            || json!({ "score": asked.noul(CORRECTS).unwrap_or(0.0) }),
            Classified::json,
        );
        if let Some(kind) = self.interjection {
            composed[KIND] = json!(kind.code);
            composed["interjection_probability"] = json!(kind.probability);
        }
        composed
    }
}

pub fn compose_kind(asked: &Asked) -> Option<InterjectionKind> {
    if asked.error.is_some() {
        return None;
    }
    let (chosen, probability) = asked.choice(KIND)?;
    let (code, _) = KINDS.into_iter().find(|(code, _)| *code == chosen)?;
    Some(InterjectionKind {
        code,
        probability: probability.clamp(0.0, 1.0),
    })
}
