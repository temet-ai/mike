use std::sync::LazyLock;

use regex::{Captures, Regex};

const LEFT_OUT: &str = "#";

const PARTS: &str = concat!(
    r"(?P<uuid>\b[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}\b)",
    r"|(?P<code>\b(?i:SQLSTATE)\W{0,3}[0-9A-Z]{5}\b",
    r"|\b(?i:exit|code|status|HTTP(?:/[0-9.]+)?)\b\W{0,3}[0-9]{1,5}\b)",
    r"|(?P<date>\b[0-9]{4}-[0-9]{2}-[0-9]{2}",
    r"(?:[T ][0-9]{2}:[0-9]{2}(?::[0-9]{2}(?:\.[0-9]+)?)?(?:Z|[+-][0-9]{2}:?[0-9]{2})?)?",
    r"|\b[0-9]{1,2} (?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)[a-z]*\b(?: [0-9]{4}\b)?)",
    r"|(?P<hex>\b(?:0x)?[0-9a-fA-F]{7,}\b)",
    r"|(?P<number>[0-9]+(?:[.,:][0-9]+)*",
    r"(?:(?:ns|us|µs|ms|secs?|s|mins?|m|hrs?|h|d|[kKMG]i?B?)",
    r"(?:[0-9]+(?:ms|s|m|h))*\b)?)",
);

static VARIES: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(PARTS).ok());

pub fn same_reason(text: &str) -> String {
    let compared = VARIES.as_ref().map_or_else(
        || text.to_owned(),
        |varies| {
            varies
                .replace_all(text, |found: &Captures<'_>| compared_as(text, found))
                .into_owned()
        },
    );
    compared.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn compared_as(text: &str, found: &Captures<'_>) -> String {
    let Some(whole) = found.get(0) else {
        return String::new();
    };
    let matched = whole.as_str();
    let kept = if found.name("code").is_some() {
        true
    } else if found.name("hex").is_some() {
        !matched.bytes().any(|byte| byte.is_ascii_digit())
    } else {
        found.name("number").is_some() && in_a_name(text, whole.start(), whole.end())
    };
    if kept { matched } else { LEFT_OUT }.to_owned()
}

fn in_a_name(text: &str, start: usize, end: usize) -> bool {
    let of_a_name = |c: &char| {
        c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '#' | '~' | '@' | '+')
    };
    let before = text[..start].chars().rev().take_while(of_a_name);
    let after = text[end..].chars().take_while(of_a_name);
    before.chain(after).any(char::is_alphabetic)
}
