pub mod cache;
pub mod compose;
pub mod context;
pub mod features;
mod own_failure;
pub mod questions;

#[cfg(test)]
mod context_tests;
#[cfg(test)]
mod tests;

use std::sync::LazyLock;
use std::time::Instant;

use regex::Regex;
use serde_json::{Value, json};

pub use compose::{PROD_AT, Verdict, compose};
pub use own_failure::about_this_call_only;
pub use questions::{POINT, QUESTION_SET};

use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::text::{head_chars, tail_chars};
use crate::llm::decisions::trace::{ByRule, Delivery, ItemEffect};
use crate::point_evidence::numbers::with_numbers;

const MESSAGE_CHARS: usize = 600;
const REPLY_TAIL_CHARS: usize = 300;

static PROD_LIST_V1: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^(continue|go on|go ahead|carry on|proceed|keep going|\?+|status\??|any update\??|and\??|well\??|ping|still there\??|hello\??)[.!?]*$").ok()
});

pub fn is_prod(message: &str) -> bool {
    PROD_LIST_V1
        .as_ref()
        .is_some_and(|re| re.is_match(message.trim()))
}

pub fn settled_by_the_words(
    message: &str,
    reply_tail: Option<&str>,
    context: &context::Context,
) -> Option<bool> {
    if context.has_picture {
        return Some(false);
    }
    (is_prod(message) && !context::offers_a_choice(reply_tail)).then_some(true)
}

pub fn reply_tail(previous_reply: Option<&str>) -> Option<&str> {
    let reply = previous_reply?.trim();
    (!reply.is_empty()).then(|| tail_chars(reply, REPLY_TAIL_CHARS))
}

pub fn state(message: &str, previous_reply: Option<&str>) -> Value {
    json!({
        "message": head_chars(message.trim(), MESSAGE_CHARS),
        "message_chars": message.trim().chars().count(),
        "previous_reply_tail": reply_tail(previous_reply),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nudge {
    Decided(bool),
    UnusableAnswer,
    NoAnswer,
}

fn numbered_state(message: &str, previous_reply: Option<&str>, around: &context::Context) -> Value {
    let state = state(message, previous_reply);
    let numbers = features::of(&state, around);
    with_numbers(state, [(questions::ONLY_NUDGE.to_owned(), numbers)].into())
}

const CONSUMER: &str = "lesson_proposer";

fn action(is_prod: bool) -> &'static str {
    if is_prod { "leave_out" } else { "keep" }
}

fn used_at(turn_id: i64, is_prod: bool) -> String {
    format!("turn:{turn_id}/{}", action(is_prod))
}

pub fn used(turn_id: i64, is_prod: bool, receipt: String) -> Delivery {
    Delivery::arrived(
        CONSUMER,
        used_at(turn_id, is_prod),
        receipt,
        chrono::Utc::now(),
    )
}

fn effect(is_prod: bool, subject: &DecisionSubject) -> [ItemEffect; 1] {
    [ItemEffect {
        effective: Some(json!(is_prod)),
        destination: subject.operator_turn_id.map(|turn| used_at(turn, is_prod)),
        ..ItemEffect::new(questions::ONLY_NUDGE.to_owned(), CONSUMER, action(is_prod))
    }]
}

async fn recorded_answer(
    decider: &Decider,
    state: &Value,
    subject: &DecisionSubject,
) -> Option<bool> {
    let asked = decider
        .reuse(
            QUESTION_SET,
            state,
            &questions::questions(),
            subject,
            cache::TTL,
        )
        .await?;
    let is_prod = compose(&asked).filter(|_| decider.applies())?.is_prod;
    decider
        .mark_items(
            &asked,
            asked.composed(json!({})),
            "chosen",
            &effect(is_prod, subject),
        )
        .await;
    Some(is_prod)
}

async fn answer_by_rule(
    decider: &Decider,
    state: &Value,
    subject: &DecisionSubject,
    is_prod: bool,
) {
    let answer = crate::llm::decisions::Answer::Noul {
        noul: if is_prod { 1.0 } else { 0.0 },
        confidence: None,
    };
    let asked = decider.settled_by_rule(
        QUESTION_SET,
        state,
        &questions::questions(),
        subject,
        ByRule {
            rule: if is_prod {
                "listed_nudge"
            } else {
                "has_a_picture"
            },
            answers: [(questions::ONLY_NUDGE.to_owned(), answer)].into(),
        },
    );
    decider
        .mark_items(
            &asked,
            asked.composed(json!({})),
            "chosen",
            &effect(is_prod, subject),
        )
        .await;
}

pub async fn detect(
    decider: Option<&Decider>,
    message: &str,
    previous_reply: Option<&str>,
    subject: DecisionSubject,
) -> Nudge {
    let regex_answer = message.trim().is_empty() || is_prod(message);
    let Some(decider) = decider else {
        return Nudge::Decided(regex_answer);
    };
    if message.trim().is_empty() {
        return Nudge::Decided(regex_answer);
    }
    let around = context::load(decider.persist(), subject.operator_turn_id).await;
    if let Some(is_prod) = settled_by_the_words(message, reply_tail(previous_reply), &around)
        && decider.applies()
    {
        let facts = numbered_state(message, previous_reply, &around);
        answer_by_rule(decider, &facts, &subject, is_prod).await;
        return Nudge::Decided(is_prod);
    }
    let answerer = decider.answerer(QUESTION_SET);
    let key = cache::NudgeCache::key(&answerer, message, reply_tail(previous_reply));
    if let Some(is_prod) = cache::SHARED.get(key, Instant::now()) {
        return Nudge::Decided(is_prod);
    }
    let facts = numbered_state(message, previous_reply, &around);
    if let Some(is_prod) = recorded_answer(decider, &facts, &subject).await {
        cache::SHARED.put(key, is_prod, Instant::now());
        return Nudge::Decided(is_prod);
    }
    let asked = decider
        .ask(
            QUESTION_SET,
            facts,
            questions::questions(),
            subject.clone(),
            json!({ "prod_at": PROD_AT }),
        )
        .await;
    let verdict = compose(&asked);
    let used = verdict.filter(|_| decider.applies());
    let composed = json!({
        "score": verdict.map_or(0.0, |v| v.score()),
        "regex_said_prod": regex_answer,
    });
    let applied = if used.is_some() { "chosen" } else { "none" };
    let effects = used.map(|verdict| effect(verdict.is_prod, &subject));
    decider
        .mark_items(
            &asked,
            asked.composed(composed),
            applied,
            effects.as_ref().map_or(&[], |found| found.as_slice()),
        )
        .await;
    if !decider.applies() {
        return Nudge::Decided(regex_answer);
    }
    match used {
        Some(verdict) => {
            cache::SHARED.put(key, verdict.is_prod, Instant::now());
            Nudge::Decided(verdict.is_prod)
        }
        None if asked.error.is_none() || about_this_call_only(&asked) => Nudge::UnusableAnswer,
        None => Nudge::NoAnswer,
    }
}
