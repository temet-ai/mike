pub mod cache;
pub mod compose;
mod own_failure;
pub mod questions;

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

const MESSAGE_CHARS: usize = 600;
const REPLY_TAIL_CHARS: usize = 300;
const PROD_MAX_CHARS: usize = 20;

static PROD_LIST_V1: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^(continue|go on|go ahead|carry on|proceed|keep going|\?+|status\??|any update\??|and\??|well\??|ping|still there\??|hello\??)[.!?]*$").ok()
});

pub fn is_prod(message: &str) -> bool {
    let trimmed = message.trim();
    trimmed.chars().count() <= PROD_MAX_CHARS
        || PROD_LIST_V1.as_ref().is_some_and(|re| re.is_match(trimmed))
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

async fn recorded_answer(
    decider: &Decider,
    message: &str,
    previous_reply: Option<&str>,
) -> Option<bool> {
    let (_, asked) = crate::llm::decisions::reuse::recent_answers(
        decider.persist(),
        POINT,
        QUESTION_SET,
        &state(message, previous_reply),
        cache::TTL,
    )
    .await?;
    compose(&asked)
        .filter(|_| decider.applies())
        .map(|verdict| verdict.is_prod)
}

pub async fn detect(
    decider: Option<&Decider>,
    message: &str,
    previous_reply: Option<&str>,
    subject: DecisionSubject,
) -> Nudge {
    let regex_answer = is_prod(message);
    let Some(decider) = decider else {
        return Nudge::Decided(regex_answer);
    };
    if message.trim().is_empty() {
        return Nudge::Decided(regex_answer);
    }
    let key = cache::NudgeCache::key(message, reply_tail(previous_reply));
    if let Some(is_prod) = cache::SHARED.get(key, Instant::now()) {
        return Nudge::Decided(is_prod);
    }
    if let Some(is_prod) = recorded_answer(decider, message, previous_reply).await {
        cache::SHARED.put(key, is_prod, Instant::now());
        return Nudge::Decided(is_prod);
    }
    let asked = decider
        .ask(
            QUESTION_SET,
            state(message, previous_reply),
            questions::questions(),
            subject,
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
    decider
        .mark(&asked, asked.composed(composed), applied)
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
