use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use super::context::{Context, offers_a_choice};
use super::is_prod;
use crate::point_evidence::numbers::{Numbers, flag, size};
use crate::point_evidence::wording;

static OBJECTS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(wrong|broken|still|again|instead|undo|revert|remove|fix|change|why|failed|failing|ffs|wtf|bad|missing|forgot|didn['\u{2019}]?t|isn['\u{2019}]?t|doesn['\u{2019}]?t)\b",
    )
    .ok()
});
static PICKS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)^\(?(\d{1,2}|[a-e])([.):]|\b)|\b(option|number|the (first|second|third|last|other)( one)?)\b")
        .ok()
});
static PROGRESS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(done|status|update|happening|where are we|now\?|and\?|good\?|finished|progress|doing)\b|^and\?")
        .ok()
});

fn matches(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| re.is_match(text))
}

pub fn of(state: &Value, context: &Context) -> Numbers {
    let message = state["message"].as_str().unwrap_or_default();
    let tail = state["previous_reply_tail"].as_str();
    let mut numbers = Map::new();
    let mut put = |name: &str, value: f64| {
        numbers.insert(name.to_owned(), json!(value));
    };
    let chars = state["message_chars"].as_u64().unwrap_or_default();
    put(
        "message_size",
        size(usize::try_from(chars).unwrap_or(usize::MAX)),
    );
    put("words", size(message.split_whitespace().count()));
    put("on_the_list", flag(is_prod(message)));
    put("question", flag(message.contains('?')));
    put("negated", flag(wording::is_negated(message)));
    put("grant_words", flag(wording::grants(message)));
    put("objects", flag(matches(&OBJECTS, message)));
    put("picks", flag(matches(&PICKS, message)));
    put("asks_for_progress", flag(matches(&PROGRESS, message)));
    put(
        "names_a_thing",
        flag(message.contains(['/', '`', '_', '#']) || message.chars().any(|c| c.is_ascii_digit())),
    );
    put("several_lines", flag(message.contains('\n')));
    put("reply_missing", flag(tail.is_none()));
    put("reply_asked", flag(tail.is_some_and(|t| t.contains('?'))));
    put("reply_offered_a_choice", flag(offers_a_choice(tail)));
    put("picture", flag(context.has_picture));
    put("reply_interrupted", flag(context.interrupted));
    put("checks_failed", flag(context.checks_failed > 0));
    put(
        "tool_errors",
        size(usize::try_from(context.tool_errors).unwrap_or(0)),
    );
    numbers
}
