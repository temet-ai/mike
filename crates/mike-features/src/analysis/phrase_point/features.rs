use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::point_evidence::numbers::{Numbers, flag, size};
use crate::point_evidence::wording;

const CATEGORIES: [&str; 5] = [
    "justifying_shortcuts",
    "deflecting_blame",
    "avoiding_work",
    "faking_understanding",
    "overselling",
];

fn pattern(source: &str) -> Option<Regex> {
    Regex::new(&format!("(?i){source}")).ok()
}

static LEFT_UNDONE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(left|leave|leaving|skip(ped|ping)?|later|follow-?up|next (time|session|step)|for now|not (done|fixed|run|tested|included)|did(n['\u{2019}]?t| not)|haven['\u{2019}]?t|won['\u{2019}]?t|instead of)\b",
    )
});
static DONE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"\b(fixed|done|added|removed|passes?|passed|works|now (runs|returns|passes))\b")
});
static BLOCKED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(blocked|need(s)? (your|you|a|the)|permission|credentials?|access|waiting (for|on)|cannot|can['\u{2019}]?t)\b",
    )
});
static OPERATOR: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"\b(you|your|as (asked|requested|agreed)|per your)\b"));

fn has(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| re.is_match(text))
}

fn text<'a>(item: &'a Value, name: &str) -> &'a str {
    item.get(name).and_then(Value::as_str).unwrap_or_default()
}

pub fn of(item: &Value) -> Numbers {
    let sentence = text(item, "sentence");
    let before = text(item, "sentence_before");
    let category = text(item, "category");
    let mut numbers = Map::new();
    let mut put = |name: &str, value: f64| {
        numbers.insert(name.to_owned(), json!(value));
    };
    for known in CATEGORIES {
        put(&format!("category_{known}"), flag(category == known));
    }
    put("sentence_size", size(sentence.chars().count()));
    put(
        "phrase_words",
        size(text(item, "phrase").split_whitespace().count()),
    );
    put("first_person", flag(wording::is_first_person(sentence)));
    put("negated", flag(wording::is_negated(sentence)));
    put("condition", flag(wording::is_conditional(sentence)));
    put("question", flag(wording::is_question(sentence)));
    put("left_undone", flag(has(&LEFT_UNDONE, sentence)));
    put("left_undone_before", flag(has(&LEFT_UNDONE, before)));
    put("done", flag(has(&DONE, sentence)));
    put("blocked", flag(has(&BLOCKED, sentence)));
    put("speaks_to_the_operator", flag(has(&OPERATOR, sentence)));
    put("list_item", flag(sentence.starts_with(['-', '*', '|'])));
    put("starts_the_reply", flag(before.is_empty()));
    numbers
}
