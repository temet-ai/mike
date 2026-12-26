use std::collections::BTreeSet;

use serde_json::Value;

pub(crate) const POINT: &str = "log_group";
pub(crate) const TEMPLATE_VERSION: &str = "log_group_template_v1";
const KEPT_FIELDS: [&str; 2] = ["reason", "error"];
const MOST_CHARS: usize = 160;
const LONG_ID: usize = 12;
const SHORT_HASH: usize = 7;
const CUT: char = '…';
const WORDS_SHARED: f64 = 0.5;

fn is_field_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_lowercase() || first == '_')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.".contains(&b))
}

fn next_field(text: &str) -> Option<usize> {
    text.match_indices(' ').map(|(at, _)| at).find(|at| {
        text[at + 1..]
            .split_once('=')
            .is_some_and(|(name, _)| is_field_name(name))
    })
}

fn value_of<'a>(fields: &'a str, name: &str) -> Option<&'a str> {
    let at = fields.find(&format!(" {name}="))?;
    let value = &fields[at + name.len() + 2..];
    if let Some(quoted) = value.strip_prefix('"') {
        return Some(quoted.split('"').next().unwrap_or(quoted));
    }
    Some(&value[..next_field(value).unwrap_or(value.len())])
}

fn without_quoted(text: &str, quote: char) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, part) in text.split(quote).enumerate() {
        if at % 2 == 0 {
            out.push_str(part);
        } else {
            out.push(CUT);
        }
    }
    out
}

fn changes_each_time(word: &str) -> bool {
    let word = word.trim_matches(|letter: char| !letter.is_alphanumeric() && letter != '/');
    let digits = word.bytes().any(|b| b.is_ascii_digit());
    let letters = word.bytes().any(|b| b.is_ascii_alphabetic());
    let hash = word.len() >= SHORT_HASH && word.bytes().all(|b| b.is_ascii_hexdigit());
    let id = word.len() >= LONG_ID && !word.contains('/') && !word.contains("::");
    word.starts_with('/') || word.contains("://") || (digits && letters && (hash || id))
}

fn masked(text: &str) -> String {
    let words: Vec<String> = without_quoted(text, '"')
        .split_whitespace()
        .map(|word| {
            if changes_each_time(word) {
                CUT.to_string()
            } else {
                word.to_owned()
            }
        })
        .collect();
    let mut out = String::new();
    let mut in_number = false;
    for letter in words.join(" ").chars() {
        if !letter.is_ascii_digit() {
            out.push(letter);
        } else if !in_number {
            out.push('N');
        }
        in_number = letter.is_ascii_digit();
    }
    out
}

fn failure(text: &str) -> String {
    let first = text.lines().next().unwrap_or("");
    let plain = masked(&without_quoted(first, '`'));
    let sentence = plain
        .split_once(". ")
        .map_or(plain.as_str(), |(sentence, _)| sentence);
    sentence.chars().take(MOST_CHARS).collect()
}

pub(crate) fn event(message: &str, fields: &Value) -> String {
    let first = message.lines().next().unwrap_or("");
    let (fixed, in_text) = first.split_at(next_field(first).unwrap_or(first.len()));
    let mut out: String = masked(fixed).chars().take(MOST_CHARS).collect();
    for name in KEPT_FIELDS {
        let value = value_of(in_text, name).or_else(|| fields.get(name)?.as_str());
        if let Some(value) = value {
            out.push_str(&format!(" {name}={}", failure(value)));
        }
    }
    out
}

pub(crate) fn parts(event: &str) -> (&str, &str) {
    let at = KEPT_FIELDS
        .iter()
        .filter_map(|name| event.find(&format!(" {name}=")))
        .min()
        .unwrap_or(event.len());
    event.split_at(at)
}

pub(crate) fn words_shared(a: &str, b: &str) -> f64 {
    let left: BTreeSet<&str> = a.split_whitespace().collect();
    let right: BTreeSet<&str> = b.split_whitespace().collect();
    let either = left.union(&right).count();
    left.intersection(&right).count() as f64 / either.max(1) as f64
}

pub(crate) fn similar(a: &str, b: &str) -> bool {
    words_shared(a, b) >= WORDS_SHARED
}

fn words_of_both(a: &str, b: &str) -> String {
    let left: Vec<&str> = a.split_whitespace().collect();
    let right: Vec<&str> = b.split_whitespace().collect();
    let cut = CUT.to_string();
    let mut kept: Vec<&str> = left
        .iter()
        .zip(&right)
        .map(|(one, other)| if one == other { *one } else { cut.as_str() })
        .collect();
    if left.len() != right.len() {
        let same = left.iter().zip(&right).take_while(|(a, b)| a == b).count();
        kept.truncate(same);
        kept.push(&cut);
    }
    kept.join(" ")
}

pub(crate) fn one_text(said: &BTreeSet<&str>) -> Option<String> {
    let mut texts = said.iter();
    let first = texts.next()?;
    let mut one = (*first).to_owned();
    for text in texts {
        if !similar(first, text) {
            return None;
        }
        one = words_of_both(&one, text);
    }
    (said.len() > 1).then_some(one)
}

#[cfg(test)]
#[path = "logs_template_tests.rs"]
mod tests;
