use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::value::RawValue;

use super::topic_line::{entry_in, topic_of};
use crate::lesson_delivery::held::find;
use crate::wire::system_reminder::{CLOSE, OPEN_PREFIX, Producer};

pub const SINGULAR_LINE: &str = "Project memory topic relevant here: ";
pub const PLURAL_LINE: &str = "Project memory topics relevant here: ";
const MARKER: &str = "Project memory topic";
const HOOK_CONTEXT: &str = "hook additional context: ";
const JOIN: &str = ", ";

#[derive(Deserialize)]
struct Conversation<'a> {
    #[serde(borrow, default)]
    messages: Vec<Message<'a>>,
}

#[derive(Deserialize)]
struct Message<'a> {
    role: &'a str,
    #[serde(borrow)]
    content: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    User,
    System,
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
    let mut found: Vec<CarriedTopic> = Vec::new();
    for (place, text) in client_texts(original) {
        for (start, plural) in line_starts(&text) {
            if !added_by_a_client(place, &text[..start]) {
                continue;
            }
            for carried in carried_at(&text, (start, plural), known_topics) {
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

fn client_texts(original: &[u8]) -> Vec<(Place, String)> {
    if find(original, MARKER.as_bytes()).is_none() {
        return Vec::new();
    }
    let Ok(conversation) = serde_json::from_slice::<Conversation<'_>>(original) else {
        return Vec::new();
    };
    let mut texts = Vec::new();
    for message in conversation.messages {
        let place = match message.role {
            "user" => Place::User,
            "system" => Place::System,
            _ => continue,
        };
        if !message.content.get().contains(MARKER) {
            continue;
        }
        match serde_json::from_str::<Content>(message.content.get()) {
            Ok(Content::Text(text)) => texts.push((place, text)),
            Ok(Content::Blocks(blocks)) => texts.extend(
                blocks
                    .into_iter()
                    .filter(|block| block.kind == "text")
                    .filter_map(|block| Some((place, block.text?))),
            ),
            Err(_) => {}
        }
    }
    texts
}

fn added_by_a_client(place: Place, before: &str) -> bool {
    let starts_a_line =
        before.is_empty() || before.ends_with('\n') || before.ends_with(HOOK_CONTEXT);
    let in_reminder = before.matches(OPEN_PREFIX).count() > before.matches(CLOSE).count();
    starts_a_line && (place == Place::System || in_reminder)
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
