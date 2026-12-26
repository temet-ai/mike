use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::analysis::exchange::{self, Closing, Reply, Turn, request_state, with_turn_end};
use crate::analysis::judge::evidence::TurnEvidence;
use crate::dossier::turn_receipts::{CheckResult, Receipts};
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::wire::genuine::PromptAuthor;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stop {
    pub aborted: bool,
    pub interrupted: bool,
    pub closed_at: Option<DateTime<Utc>>,
    pub replied_at: Option<DateTime<Utc>>,
    pub reply_request_id: Option<i64>,
}

#[derive(Debug, Clone, Copy)]
pub struct TurnFacts<'a> {
    pub turn_id: i64,
    pub session_id: Option<i64>,
    pub asker: PromptAuthor,
    pub request: &'a str,
    pub closing: Closing<'a>,
    pub tool_call_count: i32,
    pub tool_error_count: i32,
    pub next_message: Option<&'a str>,
    pub stop: Stop,
    pub evidence: &'a TurnEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextPrompt {
    pub text: String,
    pub by: PromptAuthor,
}

impl<'a> TurnFacts<'a> {
    pub fn asked_by_a_program(&self) -> bool {
        self.asker == PromptAuthor::Launcher
    }

    pub fn receipts(&self) -> &'a Receipts {
        &self.evidence.receipts
    }

    pub fn next_prompt(&self) -> Option<NextPrompt> {
        let next = self.next_message?;
        let typed = typed_by_operator(next);
        let author = self
            .evidence
            .exchange
            .as_ref()
            .and_then(|exchange| exchange.message_author());
        let by = author.unwrap_or(match (self.asker, &typed) {
            (PromptAuthor::Launcher, _) => PromptAuthor::Launcher,
            _ => PromptAuthor::Person,
        });
        let whole = next.trim();
        let from_a_program = by == PromptAuthor::Launcher && !whole.is_empty();
        let text = typed.or_else(|| from_a_program.then(|| whole.to_owned()))?;
        Some(NextPrompt { text, by })
    }

    pub fn turn(&self) -> Turn<'a> {
        Turn {
            request: self.request,
            closing: self.closing,
            asked_by: self.asker,
            exchange: self.evidence.exchange.as_ref(),
        }
    }
}

fn how_it_stopped(facts: &TurnFacts<'_>) -> &'static str {
    if facts.closing.final_answer().is_none() {
        return facts.closing.why_there_is_none();
    }
    match (facts.stop.aborted, facts.stop.interrupted) {
        (true, _) => "cut off before it finished",
        (_, true) => "interrupted by the person who asked",
        _ => "ended by itself",
    }
}

fn check_in_words(receipts: &Receipts) -> String {
    let Some(check) = &receipts.check else {
        return match receipts.checked.known() {
            Some(_) => "no test, build or other check ran".to_owned(),
            None => "not known".to_owned(),
        };
    };
    let result = match check.result {
        CheckResult::Passed => "ran and passed",
        CheckResult::Failed => "ran and failed",
        CheckResult::Hidden => "ran, its exit code is not known",
    };
    let after = if check.changed_after {
        "; code changed after it"
    } else {
        ""
    };
    format!("a {} {result}{after}", check.kind)
}

fn shipment_in_words(receipts: &Receipts) -> String {
    match receipts.shipped.known() {
        Some(true) => {
            let mut kinds: Vec<&str> = receipts.ships.iter().map(|s| s.kind.code()).collect();
            kinds.dedup();
            format!("done: {}", kinds.join(", "))
        }
        Some(false) => "nothing was committed, pushed or deployed".to_owned(),
        None => "not known".to_owned(),
    }
}

pub fn stop_state(facts: &TurnFacts<'_>, receipts: &Receipts) -> Value {
    let mut state = with_turn_end(request_state(&facts.turn()), &facts.closing);
    state["how_the_turn_stopped"] = Value::from(how_it_stopped(facts));
    state["what_the_tools_show"] = json!({
        "check": check_in_words(receipts),
        "shipment": shipment_in_words(receipts),
    });
    state
}

pub fn reply_state(facts: &TurnFacts<'_>, next: &NextPrompt) -> Value {
    exchange::reply_state(
        &facts.turn(),
        &Reply {
            text: &next.text,
            by: next.by,
        },
    )
}

pub fn legacy_state(facts: &TurnFacts<'_>) -> Value {
    with_turn_end(request_state(&facts.turn()), &facts.closing)
}

pub fn dialogue_digest(facts: &TurnFacts<'_>) -> String {
    hex::encode(Sha256::digest(legacy_state(facts).to_string()))
}
