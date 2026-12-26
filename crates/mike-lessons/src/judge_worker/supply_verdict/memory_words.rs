use crate::wire::mail_text::MAIL_LEAD;
use crate::wire::system_reminder::{CLOSE as REMINDER_CLOSE, OPEN_PREFIX as REMINDER_OPEN};

const CARD_TAGS: [&str; 3] = ["[thread:", "[entry:", "[keeper:"];
const CHANNEL_OPEN: &str = "<channel ";
const CHANNEL_CLOSE: &str = "</channel>";

fn without_card_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = CARD_TAGS.iter().filter_map(|tag| rest.find(tag)).min() {
        let Some(close) = rest[at..].find(']') else {
            break;
        };
        out.push_str(&rest[..at]);
        rest = &rest[at + close + 1..];
    }
    out.push_str(rest);
    out.trim_end().to_owned()
}

fn without_envelope(line: &str) -> &str {
    let mut text = line.trim();
    if text.starts_with(REMINDER_OPEN) {
        text = text.split_once('>').map_or("", |(_, rest)| rest.trim());
    }
    if text.starts_with(CHANNEL_OPEN) {
        text = text.split_once('>').map_or("", |(_, rest)| rest.trim());
    }
    text = text
        .strip_suffix(REMINDER_CLOSE)
        .or_else(|| text.strip_suffix(CHANNEL_CLOSE))
        .unwrap_or(text)
        .trim();
    match text
        .strip_prefix(MAIL_LEAD)
        .and_then(|rest| rest.split_once(": "))
    {
        Some((_, body)) => body,
        None => text,
    }
}

pub fn memory_text(text: &str) -> String {
    text.lines()
        .map(|line| without_card_tags(without_envelope(line)))
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}
