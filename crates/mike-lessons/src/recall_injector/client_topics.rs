use std::collections::BTreeSet;

use super::topic_line::{entry_in, topic_of};
use crate::wire::system_reminder::{CLOSE, OPEN_PREFIX, Producer};

pub const SINGULAR_LINE: &str = "Project memory topic relevant here: ";
pub const PLURAL_LINE: &str = "Project memory topics relevant here: ";
const JOIN: &str = ", ";

fn note_opens() -> [String; 2] {
    let source = Producer::MemoryNote.source();
    [
        format!("{OPEN_PREFIX} source=\\\"{source}\\\""),
        format!("{OPEN_PREFIX} source=\"{source}\""),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TopicRoute {
    Mod,
    Tether,
}

impl TopicRoute {
    pub fn as_str(self) -> &'static str {
        match self {
            TopicRoute::Mod => "mod",
            TopicRoute::Tether => "tether",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CarriedTopic {
    pub topic: String,
    pub route: TopicRoute,
    pub text: String,
}

pub fn topics_of(original: &[u8], known_topics: &BTreeSet<String>) -> Vec<CarriedTopic> {
    let body = String::from_utf8_lossy(original);
    let mut found: Vec<CarriedTopic> = Vec::new();
    for (start, plural) in line_starts(&body) {
        let prefix = if plural { PLURAL_LINE } else { SINGULAR_LINE };
        let rest = &body[start + prefix.len()..];
        let list = if plural {
            list_text(rest).to_owned()
        } else {
            entry_in(escaped_line(rest)).map_or_else(|| list_text(rest).to_owned(), unescaped)
        };
        let in_note = inside_memory_note(&body[..start]);
        let route = match (plural, in_note) {
            (true, true) => TopicRoute::Mod,
            (false, true) => continue,
            (_, false) => TopicRoute::Tether,
        };
        let names = if plural {
            only_split(&list, known_topics)
        } else {
            let topic = topic_of(&list);
            known_topics.contains(topic).then(|| vec![topic.to_owned()])
        };
        let text = format!("{prefix}{list}.");
        for topic in names.unwrap_or_default() {
            if !found.iter().any(|t| t.topic == topic && t.route == route) {
                found.push(CarriedTopic {
                    topic,
                    route,
                    text: text.clone(),
                });
            }
        }
    }
    found
}

pub fn proxy_note_entries(injected: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for (start, _) in injected.match_indices(SINGULAR_LINE) {
        let rest = &injected[start + SINGULAR_LINE.len()..];
        let line = rest.lines().next().unwrap_or_default();
        let entry = entry_in(line).unwrap_or_else(|| list_text(rest));
        if !entry.is_empty() && !entries.iter().any(|known| known == entry) {
            entries.push(entry.to_owned());
        }
    }
    entries
}

fn line_starts(body: &str) -> Vec<(usize, bool)> {
    let mut starts: Vec<(usize, bool)> = body
        .match_indices(SINGULAR_LINE)
        .map(|(at, _)| (at, false))
        .chain(body.match_indices(PLURAL_LINE).map(|(at, _)| (at, true)))
        .collect();
    starts.sort_unstable();
    starts
}

fn escaped_line(rest: &str) -> &str {
    let bytes = rest.as_bytes();
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\n' | b'"' => break,
            b'\\' if bytes.get(at + 1) == Some(&b'n') => break,
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
    rest.get(..at).unwrap_or(rest)
}

fn unescaped(text: &str) -> String {
    serde_json::from_str(&format!("\"{text}\"")).unwrap_or_else(|_| text.to_owned())
}

fn list_text(rest: &str) -> &str {
    let end = [
        rest.find("\\n"),
        rest.find('\n'),
        rest.find('"'),
        rest.find('<'),
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or(rest.len());
    rest[..end]
        .trim_end()
        .strip_suffix('.')
        .unwrap_or(&rest[..end])
}

fn inside_memory_note(before: &str) -> bool {
    let opened = note_opens()
        .iter()
        .filter_map(|open| before.rfind(open.as_str()))
        .max();
    let Some(opened) = opened else {
        return false;
    };
    !before[opened..].contains(CLOSE)
}

fn only_split(list: &str, known: &BTreeSet<String>) -> Option<Vec<String>> {
    let mut splits = Vec::new();
    collect_splits(list, known, &mut Vec::new(), &mut splits);
    match splits.len() {
        1 => splits.pop(),
        _ => None,
    }
}

fn collect_splits(
    rest: &str,
    known: &BTreeSet<String>,
    current: &mut Vec<String>,
    out: &mut Vec<Vec<String>>,
) {
    if out.len() > 1 {
        return;
    }
    for name in known {
        let Some(after) = rest.strip_prefix(name.as_str()) else {
            continue;
        };
        if after.is_empty() {
            let mut whole = current.clone();
            whole.push(name.clone());
            out.push(whole);
        } else if let Some(next) = after.strip_prefix(JOIN) {
            current.push(name.clone());
            collect_splits(next, known, current, out);
            current.pop();
        }
    }
}

#[cfg(test)]
#[path = "client_topics_tests.rs"]
mod tests;
