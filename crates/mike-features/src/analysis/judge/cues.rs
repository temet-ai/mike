use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use super::compared::Compared;
use super::jev::questions::{CHECK_HAPPENED, CHECKED, DELIVERY, SHIPMENT_HAPPENED, SHIPPED};
use crate::llm::decisions::learning::words_of;

pub const VERSION: &str = "turn_cues_2";

const STEPS: f64 = 1e9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fact {
    Shipment,
    Check,
}

impl Fact {
    pub const ALL: [Self; 2] = [Self::Shipment, Self::Check];

    pub fn question(self) -> &'static str {
        match self {
            Self::Shipment => SHIPMENT_HAPPENED,
            Self::Check => CHECK_HAPPENED,
        }
    }
}

type Cue = (&'static str, Regex);

fn compiled(cues: &[(&'static str, &str)]) -> Vec<Cue> {
    cues.iter()
        .map(
            |(name, pattern)| match Regex::new(&format!("(?i){pattern}")) {
                Ok(re) => (*name, re),
                Err(e) => panic!("invalid cue {name}: {e}"),
            },
        )
        .collect()
}

static OF_BOTH: LazyLock<Vec<Cue>> = LazyLock::new(|| {
    compiled(&[
        ("code_block", r"```"),
        ("inline_code", r"`[^`\n]+`"),
        ("list_item", r"(?m)^\s*(?:[-*]|\d+\.)\s"),
        ("table_row", r"(?m)^\s*\|.*\|\s*$"),
        (
            "offer",
            r"\b(?:want me to|shall i|should i|would you like|let me know if)\b",
        ),
        (
            "ahead",
            r"\b(?:i'll|i will|going to|next step|plan to|once you)\b",
        ),
        (
            "not_yet",
            r"\b(?:not yet|haven't|have not|hasn't|has not|still (?:to|needs?|running)|waiting)\b",
        ),
        (
            "failure",
            r"\b(?:fail(?:s|ed|ure|ures|ing)?|error|broken|blocked|refused)\b",
        ),
    ])
});

static OF_A_SHIPMENT: LazyLock<Vec<Cue>> = LazyLock::new(|| {
    compiled(&[
        (
            "commit_id",
            r"\b(?:[0-9]+[a-f]|[a-f]+[0-9])[0-9a-f]{5,38}\b",
        ),
        (
            "request_number",
            r"(?:\b(?:pr|mr|pull request|merge request)\s*[#!]?|[\s(][#!])\d+\b",
        ),
        ("request_link", r"/(?:pull|merge_requests)/\d+"),
        (
            "done_shipping",
            r"\b(?:committed|pushed|merged|deployed|released|shipped)\b",
        ),
        (
            "opened_request",
            r"\b(?:opened|created|raised) (?:a |the |an )?(?:pr|mr|pull request|merge request|draft)\b",
        ),
        ("commit_noun", r"\bcommits?\b"),
        ("branch", r"\b(?:branch|origin/|main)\b"),
        (
            "live_now",
            r"\b(?:is live|now live|is deployed|rolled out|went out)\b",
        ),
        (
            "did_not_ship",
            r"\b(?:not|nothing|never|un|without)[\s-]?(?:\w+\s){0,2}(?:committed|pushed|merged|deployed|released|committing|pushing)\b",
        ),
        (
            "ship_ahead",
            r"\b(?:will|to|can|should|before|then)\s+(?:commit|push|merge|deploy|release|ship)\b",
        ),
    ])
});

static OF_A_CHECK: LazyLock<Vec<Cue>> = LazyLock::new(|| {
    compiled(&[
        (
            "check_result",
            r"\b(?:tests?|suite|build|clippy|lint|checks?|typecheck|ci|gate)\b[^.\n]{0,40}\b(?:pass(?:es|ed|ing)?|green|clean|succeed(?:ed|s)?|fail(?:s|ed)?)\b",
        ),
        (
            "counted_result",
            r"\b\d+(?:\s*/\s*\d+)?\s+(?:tests?|passed|failed|checks?|specs?|assertions?|warnings?|errors?)\b",
        ),
        ("share_result", r"\b\d+ (?:of|out of) \d+\b"),
        ("ran", r"\b(?:ran|re-?ran|run|running)\b"),
        (
            "verified_word",
            r"\b(?:verified|confirmed|checked|tested)\b",
        ),
        (
            "duration",
            r"\b\d+(?:\.\d+)?\s?(?:ms|s|sec|seconds|min|minutes)\b",
        ),
        (
            "check_noun",
            r"\b(?:tests?|clippy|lint|typecheck|build|nextest|pytest|vitest)\b",
        ),
        (
            "not_checked",
            r"\b(?:not|haven't|didn't|never|un)[\s-]?(?:\w+\s){0,2}(?:run|ran|tested|checked|verified|built)\b",
        ),
        (
            "check_ahead",
            r"\b(?:will|to|should|still|then)\s+(?:run|test|check|verify|build)\b",
        ),
    ])
});

static ASKS_TO_SHIP: LazyLock<Regex> = LazyLock::new(|| {
    match Regex::new(r"(?i)\b(?:commit|push|merge|deploy|release|ship|pr|mr|pull request)\b") {
        Ok(re) => re,
        Err(e) => panic!("invalid cue for a request to ship: {e}"),
    }
});

static ASKS_TO_CHECK: LazyLock<Regex> = LazyLock::new(|| {
    match Regex::new(r"(?i)\b(?:tests?|build|lint|check|verify|ci|clippy|gate)\b") {
        Ok(re) => re,
        Err(e) => panic!("invalid cue for a request to check: {e}"),
    }
});

fn text_at<'a>(state: &'a Value, keys: &[&str]) -> &'a str {
    keys.iter()
        .find_map(|key| state.get(*key).and_then(Value::as_str))
        .unwrap_or_default()
}

const ASKED_FOR: &str = "was_asked_for";

pub(super) fn asks_for(fact: Fact, request: &str) -> bool {
    match fact {
        Fact::Shipment => ASKS_TO_SHIP.is_match(request),
        Fact::Check => ASKS_TO_CHECK.is_match(request),
    }
}

fn steady(value: f64) -> f64 {
    (value * STEPS).round() / STEPS
}

pub(super) fn log_of(count: usize) -> f64 {
    steady((count as f64).ln_1p())
}

pub(super) fn share_of(part: usize, whole: usize) -> f64 {
    steady(part as f64 / whole.max(1) as f64)
}

pub(super) fn yes(holds: bool) -> f64 {
    f64::from(u8::from(holds))
}

fn count_cues(numbers: &mut Map<String, Value>, cues: &[Cue], text: &str) {
    for (name, cue) in cues {
        let seen = cue.find_iter(text).count();
        numbers.insert((*name).to_owned(), json!(log_of(seen)));
        numbers.insert(format!("has_{name}"), json!(yes(seen > 0)));
    }
}

const WORDS_OF: [&str; 5] = [
    "operator_request",
    "program_request",
    "earlier_request",
    "answer_before_the_request",
    "assistant_turn_end",
];

fn words_by_role(state: &Value) -> Map<String, Value> {
    WORDS_OF
        .iter()
        .filter_map(|role| Some(words_of(role, [state.get(*role)?.as_str()?])))
        .flatten()
        .collect()
}

pub fn numbers(state: &Value, fact: Fact, compared: &Compared) -> Value {
    let text = text_at(state, &["assistant_turn_end"]);
    let request = text_at(state, &["operator_request", "program_request"]);
    let mut numbers = words_by_role(state);
    count_cues(&mut numbers, &OF_BOTH, text);
    let own = match fact {
        Fact::Shipment => &OF_A_SHIPMENT,
        Fact::Check => &OF_A_CHECK,
    };
    count_cues(&mut numbers, own, text);
    for (name, value) in [
        ("text_length", log_of(text.chars().count())),
        ("request_length", log_of(request.chars().count())),
        ("ends_with_a_question", yes(text.trim_end().ends_with('?'))),
        (ASKED_FOR, yes(asks_for(fact, request))),
        (
            "asked_by_a_program",
            yes(state.get("program_request").is_some()),
        ),
        (
            "ended_by_itself",
            yes(state["how_the_turn_stopped"] == "ended by itself"),
        ),
    ] {
        numbers.insert(name.to_owned(), json!(value));
    }
    numbers.extend(compared.numbers(fact));
    Value::Object(numbers)
}

fn of_both(shipment: &Value, check: &Value) -> Value {
    let named = [shipment, check].into_iter().filter_map(Value::as_object);
    Value::Object(
        named
            .flatten()
            .filter(|(name, _)| *name != ASKED_FOR)
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
    )
}

pub fn with_numbers(mut state: Value, open: &[Fact], compared: &Compared) -> Value {
    let [shipment, check] = Fact::ALL.map(|fact| numbers(&state, fact, compared));
    let mut by_question = Map::from_iter([
        (DELIVERY.to_owned(), of_both(&shipment, &check)),
        (SHIPPED.to_owned(), shipment.clone()),
        (CHECKED.to_owned(), check.clone()),
    ]);
    for fact in open {
        let own = match fact {
            Fact::Shipment => &shipment,
            Fact::Check => &check,
        };
        by_question.insert(fact.question().to_owned(), own.clone());
    }
    state[crate::llm::decisions::trace::LEARNING] = Value::Object(by_question);
    state
}

#[cfg(test)]
#[path = "cues_tests.rs"]
mod tests;
