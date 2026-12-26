use std::collections::BTreeMap;

use serde_json::Value;

use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::trace::{ByRule, ItemEffect, ItemTrace};

pub const RECEIPT: &str = "check_receipt";
pub const VERDICT: &str = "fleet_verdict";
pub const STOP: &str = "stop_hook";
pub const MAIL: &str = "mailbox";
pub const OPERATOR: &str = "operator_inbox";
pub const EFFORT: &str = "effort_report";
pub const FINDING: &str = "code_finding";
pub const COMMIT: &str = "commit_report";
pub const GATE: &str = "gate_mail";
pub const PROBLEM: &str = "fleet_problem";

pub fn came_to(
    question: &str,
    (consumer, destination): (&'static str, String),
    action: &str,
) -> ItemEffect {
    ItemEffect {
        destination: Some(destination),
        ..ItemEffect::new(question, consumer, action)
    }
}

pub fn acting_on(said: Option<String>, effect: ItemEffect) -> ItemEffect {
    ItemEffect {
        effective: said.map(Value::from),
        ..effect
    }
}

pub fn overruled(by: Option<&str>, effect: ItemEffect) -> ItemEffect {
    ItemEffect {
        overridden_by: by.map(str::to_owned),
        ..effect
    }
}

pub fn yes(is_so: bool) -> Answer {
    Answer::Noul {
        noul: f64::from(u8::from(is_so)),
        confidence: None,
    }
}

pub fn picked(key: &str) -> Answer {
    Answer::Choice {
        choice: key.to_owned(),
        probabilities: BTreeMap::from([(key.to_owned(), 1.0)]),
        confidence: None,
    }
}

pub fn by_rule<const N: usize>(rule: &'static str, answers: [(&str, Answer); N]) -> ByRule {
    ByRule {
        rule,
        answers: answers
            .into_iter()
            .map(|(key, answer)| (key.to_owned(), answer))
            .collect(),
    }
}

pub fn done(decider: &Decider, action: &'static str) -> &'static str {
    if decider.applies() { action } else { "none" }
}

pub fn named(items: impl IntoIterator<Item = (String, String)>) -> BTreeMap<String, ItemTrace> {
    items
        .into_iter()
        .map(|(question, item)| (question, ItemTrace::of(item)))
        .collect()
}
