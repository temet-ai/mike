use super::resolve_text::{operator_text, typed_words};
use crate::wire::genuine::PromptKind;
use crate::wire::genuine::markers::{
    CROSS_SESSION_MESSAGE, MID_TURN_LEAD_IN, PLUGIN_PROMPT_NOTICE,
};
use crate::wire::genuine::paste::unwrapped;
use crate::wire::genuine::templates::{is_plugin_message, match_template};
use crate::wire::{mail_text, system_reminder};

const PEER_TAGS: [&str; 3] = ["hc", "teammate-message", "agent-message"];
const CHANNEL_TAG: &str = "channel";
const CHANNEL_OF_A_SESSION: &str = "from_session=";
const MIKE_MAIL_LEAD: &str = "[mike-mail:";
const COORDINATOR_LEAD: &str = "Coordinator";
const CLOSING_NOTICES: [&str; 2] = [
    PLUGIN_PROMPT_NOTICE,
    "This came from another Claude session",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Said {
    pub typed: String,
    pub text: String,
    pub only_by_peers: bool,
}

#[derive(Default)]
struct Parts {
    own: Vec<String>,
    peers: Vec<String>,
}

pub fn said(prompt: &str) -> Said {
    let mut parts = Parts {
        own: Vec::new(),
        peers: peers_reminders(prompt),
    };
    let text = operator_text(prompt).unwrap_or_default();
    for message in text.split(MID_TURN_LEAD_IN) {
        parts.add(unwrapped(message));
    }
    if parts.peers.is_empty() {
        return Said {
            typed: typed_words(&text),
            text,
            only_by_peers: false,
        };
    }
    let typed = typed_words(&parts.own.join("\n\n"));
    let only_by_peers = typed.is_empty();
    Said {
        text: if only_by_peers {
            parts.peers.join("\n")
        } else {
            typed.clone()
        },
        typed,
        only_by_peers,
    }
}

impl Parts {
    fn add(&mut self, message: &str) {
        let outside = self.take_blocks(message);
        let mut rest = outside.as_str();
        let mut opens = true;
        while let Some(start) = peers_start(rest, opens) {
            let end = peers_end(rest, start);
            self.own.push(rest[..start].to_owned());
            self.peers.push(rest[start..end].to_owned());
            rest = &rest[end..];
            opens = false;
        }
        self.own.push(rest.to_owned());
    }

    fn take_blocks(&mut self, message: &str) -> String {
        let mut outside = String::with_capacity(message.len());
        let mut rest = message;
        while let Some(at) = rest.find('<') {
            outside.push_str(&rest[..at]);
            rest = &rest[at..];
            let len = match peers_block(rest) {
                Some((len, inside)) => {
                    self.peers.push(inside.to_owned());
                    len
                }
                None => {
                    outside.push('<');
                    1
                }
            };
            rest = &rest[len..];
        }
        outside.push_str(rest);
        outside
    }
}

fn peers_block(text: &str) -> Option<(usize, &str)> {
    let name = text
        .strip_prefix('<')?
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .next()?;
    if name != CHANNEL_TAG && !PEER_TAGS.contains(&name) {
        return None;
    }
    let (opening, after) = text.split_once('>')?;
    if name == CHANNEL_TAG && !opening.contains(CHANNEL_OF_A_SESSION) {
        return None;
    }
    let close = format!("</{name}>");
    let end = after.find(&close)?;
    Some((opening.len() + 1 + end + close.len(), &after[..end]))
}

fn peers_reminders(prompt: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = prompt;
    while let Some(at) = rest.find(system_reminder::OPEN_PREFIX) {
        rest = &rest[at..];
        let Some(len) = system_reminder::open_tag_len(rest) else {
            rest = &rest[system_reminder::OPEN_PREFIX.len()..];
            continue;
        };
        let inside = &rest[len..];
        let end = inside.find(system_reminder::CLOSE).unwrap_or(inside.len());
        if starts_a_peers_message(&inside[..end], true) {
            found.push(inside[..end].to_owned());
        }
        rest = &inside[end..];
    }
    found
}

fn peers_start(text: &str, opens: bool) -> Option<usize> {
    std::iter::once(0)
        .chain(text.match_indices("\n\n").map(|(at, gap)| at + gap.len()))
        .find(|&at| starts_a_peers_message(&text[at..], opens && at == 0))
}

fn peers_end(text: &str, start: usize) -> usize {
    let message = &text[start..];
    CLOSING_NOTICES
        .iter()
        .filter_map(|notice| message.find(notice))
        .min()
        .and_then(|notice| message[notice..].find('\n').map(|line| notice + line))
        .map_or(text.len(), |end| start + end)
}

fn starts_a_peers_message(text: &str, opens: bool) -> bool {
    let first_line = text.trim_start().lines().next().unwrap_or_default();
    let by_template = match_template(first_line) == Some(PromptKind::PeerMessage)
        && (opens || !first_line.starts_with(COORDINATOR_LEAD));
    by_template
        || is_plugin_message(first_line)
        || first_line.starts_with(MIKE_MAIL_LEAD)
        || first_line.starts_with(CROSS_SESSION_MESSAGE)
        || mail_text::is_mail_text(first_line)
}

#[cfg(test)]
#[path = "said_tests.rs"]
mod said_tests;
