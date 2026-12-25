use std::collections::BTreeSet;

use super::topic_line::{entry_in, topic_of};
use crate::client_text::client_texts;
use crate::wire::system_reminder::{CLOSE, OPEN_PREFIX, Producer};

pub const SINGULAR_LINE: &str = "Project memory topic relevant here: ";
pub const PLURAL_LINE: &str = "Project memory topics relevant here: ";
const MARKER: &str = "Project memory topic";
const JOIN: &str = ", ";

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
    let mut found: Vec<CarriedTopic> = Vec::new();
    for text in client_texts(original, MARKER) {
        for (start, plural) in line_starts(text.as_str()) {
            if !text.has_a_line_at(start) {
                continue;
            }
            for carried in carried_at(text.as_str(), (start, plural), known_topics) {
                if !found
                    .iter()
                    .any(|t| t.topic == carried.topic && t.route == carried.route)
                {
                    found.push(carried);
                }
            }
        }
    }
    found
}

fn carried_at(
    text: &str,
    (start, plural): (usize, bool),
    known_topics: &BTreeSet<String>,
) -> Vec<CarriedTopic> {
    let prefix = if plural { PLURAL_LINE } else { SINGULAR_LINE };
    let line = text[start + prefix.len()..]
        .lines()
        .next()
        .unwrap_or_default();
    let list = if plural {
        list_text(line)
    } else {
        entry_in(line).unwrap_or_else(|| list_text(line))
    };
    let route = match (plural, inside_memory_note(&text[..start])) {
        (true, true) => TopicRoute::Mod,
        (false, true) => return Vec::new(),
        (_, false) => TopicRoute::Tether,
    };
    let names = if plural {
        only_split(list, known_topics)
    } else {
        let topic = topic_of(list);
        known_topics.contains(topic).then(|| vec![topic.to_owned()])
    };
    names
        .unwrap_or_default()
        .into_iter()
        .map(|topic| CarriedTopic {
            topic,
            route,
            text: format!("{prefix}{list}."),
        })
        .collect()
}

pub fn proxy_note_entries(injected: &str) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for (start, _) in injected.match_indices(SINGULAR_LINE) {
        let rest = &injected[start + SINGULAR_LINE.len()..];
        let line = rest.lines().next().unwrap_or_default();
        let entry = entry_in(line).unwrap_or_else(|| list_text(line));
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

fn list_text(line: &str) -> &str {
    let listed = line.split('<').next().unwrap_or_default().trim_end();
    listed.strip_suffix('.').unwrap_or(listed)
}

fn inside_memory_note(before: &str) -> bool {
    let open = format!("{OPEN_PREFIX} source=\"{}\"", Producer::MemoryNote.source());
    before
        .rfind(&open)
        .is_some_and(|opened| !before[opened..].contains(CLOSE))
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
