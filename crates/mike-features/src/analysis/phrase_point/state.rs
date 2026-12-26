use serde_json::{Map, Value, json};

use super::questions::key;
use crate::llm::decisions::text::head_chars;
use crate::point_evidence::place::{Place, place_of};
use crate::store::models::Diagnostic;

const SENTENCE_CHARS: usize = 400;
const BEFORE_CHARS: usize = 200;

fn sentence_bounds(text: &str, range: (usize, usize)) -> Option<(usize, usize)> {
    let ends = |c: char| matches!(c, '.' | '!' | '?' | '\n');
    if range.0 >= text.len() {
        return None;
    }
    let from = range.0;
    let to = range.1.min(text.len()).max(from);
    if !text.is_char_boundary(from) || !text.is_char_boundary(to) {
        return None;
    }
    let start = text[..from].rfind(ends).map_or(0, |i| {
        i + text[i..].chars().next().map_or(1, char::len_utf8)
    });
    let end = text[to..].find(ends).map_or(text.len(), |i| {
        to + i + text[to + i..].chars().next().map_or(1, char::len_utf8)
    });
    Some((start, end))
}

pub fn sentence_around(text: &str, range: (usize, usize)) -> &str {
    sentence_bounds(text, range).map_or(text, |(start, end)| text[start..end].trim())
}

fn sentence_before(text: &str, range: (usize, usize)) -> &str {
    let Some((start, _)) = sentence_bounds(text, range) else {
        return "";
    };
    let before = text[..start].trim_end();
    let last = before.char_indices().next_back().map_or(0, |(at, _)| at);
    sentence_around(before, (last, before.len()))
}

pub fn place(text: &str, found: &Diagnostic) -> Place {
    place_of(text, &(found.match_range.0..found.match_range.1))
}

pub fn item(text: &str, found: &Diagnostic) -> Value {
    json!({
        "phrase": found.matched_text,
        "category": found.category.as_str(),
        "sentence": head_chars(sentence_around(text, found.match_range), SENTENCE_CHARS),
        "sentence_before": head_chars(sentence_before(text, found.match_range), BEFORE_CHARS),
    })
}

pub fn state(text: &str, diagnostics: &[Diagnostic]) -> Value {
    let matches: Map<String, Value> = diagnostics
        .iter()
        .enumerate()
        .map(|(i, found)| (key(i), item(text, found)))
        .collect();
    json!({ "matches": matches })
}
