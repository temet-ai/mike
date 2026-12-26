use serde_json::{Map, Value, json};

use crate::point_evidence::numbers::{Numbers, flag, size};
use crate::point_evidence::place::place_so_far;
use crate::point_evidence::wording;

pub fn of(state: &Value) -> Numbers {
    let word = state["word"].as_str().unwrap_or_default();
    let text = state["text"].as_str().unwrap_or_default();
    let at = text.to_lowercase().rfind(&word.to_lowercase());
    let before = at.and_then(|at| text.get(..at)).unwrap_or(text);
    let clause = before
        .rsplit(['.', '!', '?', '\n'])
        .next()
        .unwrap_or_default();
    let place = place_so_far(before);
    let mut numbers = Map::new();
    let mut put = |name: &str, value: f64| {
        numbers.insert(name.to_owned(), json!(value));
    };
    put("word_size", size(word.chars().count()));
    put("clause_size", size(clause.chars().count()));
    put("quoted", flag(place.quoted));
    put("code", flag(place.code));
    put("negated", flag(wording::is_negated(clause)));
    put("first_person", flag(wording::is_first_person(clause)));
    put("condition", flag(wording::is_conditional(clause)));
    put(
        "blames",
        flag(
            [
                "because",
                "due to",
                "failed",
                "failure",
                "caused by",
                "error",
            ]
            .iter()
            .any(|cue| clause.to_lowercase().contains(cue)),
        ),
    );
    put(
        "names_a_thing",
        flag(clause.trim_end().ends_with(" a") || clause.trim_end().ends_with(" the")),
    );
    numbers
}
