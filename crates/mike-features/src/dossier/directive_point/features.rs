use serde_json::{Map, Value, json};

use crate::point_evidence::numbers::{Numbers, flag, size};
use crate::point_evidence::wording;

const CLASSES: [&str; 7] = [
    "commit",
    "push",
    "merge",
    "deploy",
    "pr",
    "proceed",
    "ask_first",
];

fn text<'a>(item: &'a Value, name: &str) -> &'a str {
    item.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn list(item: &Value, name: &str) -> Vec<String> {
    item.get(name)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

pub fn of(item: &Value) -> Numbers {
    let sentence = text(item, "sentence");
    let class = text(item, "action_class");
    let written_as = text(item, "written_as");
    let earlier = list(item, "earlier_on_this_action");
    let turn = text(item, "turn").chars().count();
    let mut numbers = Map::new();
    let mut put = |name: &str, value: f64| {
        numbers.insert(name.to_owned(), json!(value));
    };
    for known in CLASSES {
        put(&format!("class_{known}"), flag(class == known));
    }
    for place in ["code", "quoted", "copied"] {
        put(&format!("written_{place}"), flag(written_as == place));
    }
    put("negated", flag(wording::is_negated(sentence)));
    put("grant_words", flag(wording::grants(sentence)));
    put("question", flag(wording::is_question(sentence)));
    put("condition", flag(wording::is_conditional(sentence)));
    put(
        "somebody_else",
        flag(wording::is_about_somebody_else(sentence)),
    );
    put("past", flag(wording::is_past(sentence)));
    put("first_person", flag(wording::is_first_person(sentence)));
    put("sentence_size", size(sentence.chars().count()));
    put("turn_size", size(turn));
    put(
        "opens_the_turn",
        flag(!sentence.is_empty() && text(item, "turn").trim_start().starts_with(sentence)),
    );
    put("earlier_count", size(earlier.len()));
    put(
        "earlier_ban",
        flag(earlier.iter().any(|said| wording::is_negated(said))),
    );
    numbers
}
