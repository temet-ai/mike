use super::resolve_text::{operator_text, typed_words};
use crate::wire::genuine::PromptKind;
use crate::wire::genuine::markers::{
    CROSS_SESSION_MESSAGE, MID_TURN_LEAD_IN, PLUGIN_PROMPT_NOTICE,
};
use crate::wire::genuine::paste::unwrapped;
use crate::wire::genuine::templates::{is_plugin_message, match_template};
use crate::wire::{mail_text, system_reminder};

const CHANNEL_TAG: &str = "channel";
const PEER_TAGS: [&str; 4] = ["hc", "teammate-message", "agent-message", CHANNEL_TAG];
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
        let mut at = 0;
        for block in peers_blocks(message) {
            outside.push_str(&message[at..block.start]);
            self.peers
                .push(message[block.inside..block.inside_end].to_owned());
            at = block.end;
        }
        outside.push_str(&message[at..]);
        outside
    }
}

struct Block {
    start: usize,
    inside: usize,
    inside_end: usize,
    end: usize,
}

struct Tag {
    kind: usize,
    len: usize,
    closes: bool,
}

fn peers_blocks(message: &str) -> Vec<Block> {
    let mut open: [Vec<(usize, usize)>; PEER_TAGS.len()] = Default::default();
    let mut outermost: Vec<Block> = Vec::new();
    for (at, _) in message.match_indices('<') {
        let Some(tag) = peers_tag(&message[at..]) else {
            continue;
        };
        if !tag.closes {
            open[tag.kind].push((at, at + tag.len));
            continue;
        }
        let Some((start, inside)) = open[tag.kind].pop() else {
            continue;
        };
        while outermost.pop_if(|block| block.start > start).is_some() {}
        if outermost.last().is_none_or(|block| block.end <= start) {
            outermost.push(Block {
                start,
                inside,
                inside_end: at,
                end: at + tag.len,
            });
        }
    }
    outermost
}

fn peers_tag(text: &str) -> Option<Tag> {
    let after = text.strip_prefix('<')?;
    let (closes, after) = match after.strip_prefix('/') {
        Some(after) => (true, after),
        None => (false, after),
    };
    let name = after
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .next()?;
    let kind = PEER_TAGS.iter().position(|tag| *tag == name)?;
    let end = after.find(['<', '>'])?;
    let is_a_tag = after[end..].starts_with('>')
        && (closes || name != CHANNEL_TAG || after[..end].contains(CHANNEL_OF_A_SESSION));
    is_a_tag.then(|| Tag {
        kind,
        len: text.len() - after.len() + end + 1,
        closes,
    })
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
