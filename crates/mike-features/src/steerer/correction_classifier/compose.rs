use serde_json::{Value, json};

use super::questions::{CORRECTS, KIND, KINDS, STAGE_CORRECTION};
use crate::dossier::asking::Asking;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::trace::ItemEffect;

pub const CORRECTION_AT: f64 = 0.5;
pub const CLARIFICATION_AT: f64 = 0.2;
pub const STAGE_CORRECTION_AT: f64 = 0.6;
pub const ASK_LEDGER: &str = "ask_ledger";
pub const INTERJECTIONS: &str = "interjections";
pub const OPEN_LINK: &str = "open_link";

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

impl InterjectionKind {
    fn is_acted_on(&self) -> bool {
        self.code != STAGE_CORRECTION || self.probability >= STAGE_CORRECTION_AT
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub ask: Option<Classified>,
    pub interjection: Option<InterjectionKind>,
    pub nobody_answers: bool,
    pub held_by_an_open_link: bool,
}

impl Reading {
    pub fn of(asked: &Asked) -> Self {
        Self {
            ask: compose(asked),
            interjection: compose_kind(asked),
            nobody_answers: Asking::of(asked) == Asking::Nobody,
            held_by_an_open_link: false,
        }
    }

    pub fn held_while_open(self, is_open: bool) -> Self {
        if !is_open {
            return self;
        }
        Self {
            ask: None,
            held_by_an_open_link: true,
            ..self
        }
    }

    pub fn applied(&self) -> &'static str {
        match (&self.ask, self.interjection) {
            (Some(ask), _) if ask.kind == "correction" => "warned",
            (None, None) => "none",
            _ => "passed",
        }
    }

    pub fn acted_on(&self, question: &str) -> Option<String> {
        match question {
            CORRECTS => self
                .ask
                .as_ref()
                .map(|ask| (ask.kind == "correction").to_string()),
            KIND => self
                .interjection
                .filter(InterjectionKind::is_acted_on)
                .map(|kind| kind.code.to_owned()),
            _ => None,
        }
    }

    pub fn effects(&self, asked: &Asked, request_id: i64) -> Vec<ItemEffect> {
        asked
            .answers
            .keys()
            .map(|key| {
                let effective = self.acted_on(key);
                let action = effective.clone().unwrap_or_else(|| "none".to_owned());
                let consumer = if key == KIND {
                    INTERJECTIONS
                } else {
                    ASK_LEDGER
                };
                let held = self.held_by_an_open_link && key == CORRECTS;
                ItemEffect {
                    effective: effective.map(Value::from),
                    overridden_by: held.then(|| OPEN_LINK.to_owned()),
                    destination: Some(format!("request:{request_id}")),
                    ..ItemEffect::new(key.as_str(), consumer, action)
                }
            })
            .collect()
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
