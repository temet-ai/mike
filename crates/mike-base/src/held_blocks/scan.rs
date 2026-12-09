use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

use std::sync::LazyLock;

use crate::store::persistence::messages::delta::COMPACTION_CONTINUATION_MARKER;
use crate::wire::manifest::sha256_hex;
use crate::wire::system_reminder::{CLOSE, OPEN_PREFIX, TAG};

static FORMS: LazyLock<[(String, String); 2]> = LazyLock::new(|| {
    [
        (format!("{OPEN_PREFIX} source=\""), CLOSE.to_owned()),
        (format!("&lt;{TAG} source=\""), format!("&lt;/{TAG}>")),
    ]
});
const SOURCE_MARK: &str = "system-reminder source=";
const SUMMARY_MESSAGES: usize = 3;
const SUMMARY_WINDOW_BYTES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockKey {
    pub source: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thread {
    Create,
    Continue,
    Whole,
}

#[derive(Debug, Default)]
pub struct Scanned {
    pub history: Vec<BlockKey>,
    pub tail: Vec<BlockKey>,
    pub compacted: bool,
    pub summary: Option<[u8; 32]>,
}

#[derive(Deserialize)]
struct Body<'a> {
    #[serde(borrow, default)]
    messages: Vec<&'a RawValue>,
    #[serde(borrow, default)]
    thread: Option<ThreadField<'a>>,
}

#[derive(Deserialize)]
struct ThreadField<'a> {
    #[serde(rename = "type", borrow, default)]
    kind: Option<&'a str>,
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: Value,
}

pub fn scan(body: &[u8]) -> Option<(Thread, Scanned)> {
    let parsed: Body<'_> = serde_json::from_slice(body).ok()?;
    let thread = match parsed.thread.and_then(|t| t.kind) {
        Some("continue") => Thread::Continue,
        Some(_) => Thread::Create,
        None => Thread::Whole,
    };
    let tail_start = match thread {
        Thread::Continue => 0,
        Thread::Create | Thread::Whole => after_last_assistant(&parsed.messages),
    };
    let summary = if thread == Thread::Continue {
        None
    } else {
        opening_summary(&parsed.messages)
    };
    let mut scanned = Scanned {
        compacted: summary.is_some(),
        summary,
        ..Scanned::default()
    };
    for (index, raw) in parsed.messages.iter().enumerate() {
        if !raw.get().contains(SOURCE_MARK) {
            continue;
        }
        let keys = message_blocks(raw);
        if index >= tail_start {
            scanned.tail.extend(keys);
        } else {
            scanned.history.extend(keys);
        }
    }
    Some((thread, scanned))
}

fn opening_summary(messages: &[&RawValue]) -> Option<[u8; 32]> {
    messages.iter().take(SUMMARY_MESSAGES).find_map(|raw| {
        let message = serde_json::from_str::<Message>(raw.get()).ok()?;
        let mut texts = Vec::new();
        collect_texts(&message.content, &mut texts);
        texts.iter().find_map(|text| {
            let leading = text.trim_start();
            let end = floor_char_boundary(leading, SUMMARY_WINDOW_BYTES);
            leading[..end]
                .contains(COMPACTION_CONTINUATION_MARKER)
                .then(|| Sha256::digest(text.as_bytes()).into())
        })
    })
}

fn floor_char_boundary(text: &str, at: usize) -> usize {
    let mut end = at.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

fn after_last_assistant(messages: &[&RawValue]) -> usize {
    messages
        .iter()
        .rposition(|raw| crate::conversation::role_of(raw) == Some("assistant"))
        .map_or(0, |index| index + 1)
}

fn message_blocks(raw: &RawValue) -> Vec<BlockKey> {
    let Ok(message) = serde_json::from_str::<Message>(raw.get()) else {
        return Vec::new();
    };
    if message.role == "assistant" {
        return Vec::new();
    }
    let mut texts = Vec::new();
    collect_texts(&message.content, &mut texts);
    texts.iter().flat_map(|text| blocks_in(text)).collect()
}

fn collect_texts<'v>(content: &'v Value, out: &mut Vec<&'v str>) {
    match content {
        Value::String(text) => out.push(text),
        Value::Array(blocks) => out.extend(
            blocks
                .iter()
                .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|block| block.get("text").and_then(Value::as_str)),
        ),
        _ => {}
    }
}

pub fn blocks_in(text: &str) -> Vec<BlockKey> {
    let mut found = Vec::new();
    for (open, close) in FORMS.iter() {
        let mut rest = text;
        while let Some((key, after)) = next_block(rest, open, close) {
            found.push(key);
            rest = after;
        }
    }
    found
}

fn next_block<'t>(text: &'t str, open: &str, close: &str) -> Option<(BlockKey, &'t str)> {
    let start = text.find(open)? + open.len();
    let after_open = &text[start..];
    let quote = after_open.find('"')?;
    let source = &after_open[..quote];
    let body_start = after_open[quote..].find('>')? + quote + 1;
    let body = &after_open[body_start..];
    let end = body.find(close)?;
    let inner = normalized(&body[..end]);
    let key = BlockKey {
        source: source.to_owned(),
        sha256: sha256_hex(inner.as_bytes()),
    };
    Some((key, &body[end + close.len()..]))
}

fn normalized(inner: &str) -> String {
    inner
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
