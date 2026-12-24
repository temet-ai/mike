use std::borrow::Cow;
use std::collections::HashMap;

use bytes::Bytes;
use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use super::attempts::{Attempt, AwaitedAnswer};
use super::place::{History, after_message, after_reply, identity_at, short_hash};
use super::plan::plan;
use crate::conversation::ContinuedReply;

const PLAIN_STRING_OPEN: &[u8] = br#"[{"type":"text","text":"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectedBlocks {
    pub identity: u64,
    tail: Bytes,
}

impl InjectedBlocks {
    pub fn restored(identity: u64, tail: Vec<u8>) -> Option<Self> {
        (tail.first() == Some(&b',') && tail.last() == Some(&b']')).then(|| Self {
            identity,
            tail: Bytes::from(tail),
        })
    }

    pub fn tail(&self) -> &[u8] {
        &self.tail
    }

    pub fn without(&self, texts: &[&str]) -> Option<Self> {
        let array = [b"[".as_slice(), self.tail.get(1..)?].concat();
        let mut blocks: Vec<&RawValue> = serde_json::from_slice(&array).ok()?;
        for text in texts {
            if let Some(last) = blocks.iter().rposition(|block| is_text(block, text)) {
                blocks.remove(last);
            }
        }
        if blocks.is_empty() {
            return None;
        }
        let mut tail = Vec::with_capacity(self.tail.len());
        for block in blocks {
            tail.push(b',');
            tail.extend_from_slice(block.get().as_bytes());
        }
        tail.push(b']');
        Some(Self {
            identity: self.identity,
            tail: Bytes::from(tail),
        })
    }

    pub fn at(&self, identity: u64) -> Self {
        Self {
            identity,
            tail: self.tail.clone(),
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Spliced {
    pub body: Vec<u8>,
    pub message_indices: Vec<usize>,
    pub continuation: bool,
    pub settled: Vec<InjectedBlocks>,
    pub sent_bare: Vec<u64>,
    pub tried_again: bool,
}

pub struct Captured {
    pub blocks: Vec<InjectedBlocks>,
    pub attempt: Option<Attempt>,
}

#[derive(Default)]
struct FoundBy {
    words: Option<u64>,
    exact: Option<u64>,
    after_reply: Option<u64>,
}

#[derive(Deserialize)]
pub struct MessagesShape<'a> {
    #[serde(borrow, default)]
    pub messages: Vec<&'a RawValue>,
    #[serde(borrow, default)]
    thread: Option<&'a RawValue>,
}

#[derive(Deserialize)]
pub struct ThreadShape<'a> {
    #[serde(borrow, default, rename = "type")]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    pub previous_message_id: Option<Cow<'a, str>>,
}

impl<'a> MessagesShape<'a> {
    pub fn continued(&self) -> Option<ThreadShape<'a>> {
        self.thread
            .and_then(|t| serde_json::from_str::<ThreadShape<'_>>(t.get()).ok())
            .filter(|t| t.kind.as_deref() == Some("continue"))
    }

    pub fn opening(&self) -> Option<u64> {
        match self.continued() {
            Some(_) => None,
            None => self.messages.first().and_then(|first| identity(first)),
        }
    }
}

#[derive(Deserialize)]
struct MessageShape<'a> {
    #[serde(borrow, default)]
    role: Option<Cow<'a, str>>,
    #[serde(borrow)]
    content: &'a RawValue,
}

#[derive(Deserialize)]
struct ContentLen<'a> {
    #[serde(borrow, default)]
    items: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
struct TextShape<'a> {
    #[serde(borrow, default, rename = "type")]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    text: Option<Cow<'a, str>>,
}

fn is_text(block: &RawValue, text: &str) -> bool {
    serde_json::from_str::<TextShape<'_>>(block.get()).is_ok_and(|shape| {
        shape.kind.as_deref() == Some("text") && shape.text.as_deref() == Some(text)
    })
}

fn shape(body: &[u8]) -> Option<MessagesShape<'_>> {
    serde_json::from_slice::<MessagesShape<'_>>(body).ok()
}

fn span_in(body: &[u8], inner: &str) -> Option<(usize, usize)> {
    let start = (inner.as_ptr() as usize).checked_sub(body.as_ptr() as usize)?;
    let end = start.checked_add(inner.len())?;
    (end <= body.len()).then_some((start, end))
}

fn content_span(body: &[u8], message: &RawValue) -> Option<(usize, usize)> {
    let shape: MessageShape<'_> = serde_json::from_str(message.get()).ok()?;
    span_in(body, shape.content.get())
}

pub fn has_role(message: &RawValue, role: &str) -> bool {
    serde_json::from_str::<MessageShape<'_>>(message.get())
        .ok()
        .and_then(|m| m.role)
        .is_some_and(|r| r == role)
}

pub fn is_user(message: &RawValue) -> bool {
    has_role(message, "user")
}

fn array_len(content: &[u8]) -> Option<usize> {
    let wrapped = [br#"{"items":"#.as_slice(), content, b"}"].concat();
    serde_json::from_slice::<ContentLen<'_>>(&wrapped)
        .ok()
        .map(|c| c.items.len())
}

fn strip_cache_control(value: &mut Value) {
    if let Some(obj) = value.as_object_mut() {
        obj.remove("cache_control");
        if let Some(Value::Array(items)) = obj.get_mut("content") {
            items.iter_mut().for_each(strip_cache_control);
        }
    }
}

fn content_as_blocks(value: &mut Value) {
    if let Some(Value::String(text)) = value.get("content") {
        let blocks = serde_json::json!([{ "type": "text", "text": text }]);
        value["content"] = blocks;
    }
}

pub fn identity(message: &RawValue) -> Option<u64> {
    let mut value: Value = serde_json::from_str(message.get()).ok()?;
    content_as_blocks(&mut value);
    strip_cache_control(&mut value);
    Some(short_hash(&serde_json::to_vec(&value).ok()?))
}

fn found_by(
    parsed: &MessagesShape<'_>,
    index: usize,
    words: u64,
    reply: &ContinuedReply,
) -> FoundBy {
    if answers_a_tool_call(parsed.messages[index]) {
        return FoundBy {
            words: Some(words),
            ..FoundBy::default()
        };
    }
    let mut history = History::starting_with(parsed.opening());
    let mut said_before = false;
    for earlier in &parsed.messages[..index] {
        if has_role(earlier, "assistant") {
            history.answered_with(earlier);
        } else {
            said_before |= identity(earlier) == Some(words);
        }
    }
    let after_last = history.after_reply();
    let (exact, reply) = match parsed.continued() {
        Some(thread) => (
            thread.previous_message_id.as_deref().map(after_message),
            after_last.or_else(|| reply.value().and_then(after_reply)),
        ),
        None => (Some(history.at(index)), after_last),
    };
    FoundBy {
        words: (!said_before).then_some(words),
        exact: exact.map(|place| identity_at(words, place)),
        after_reply: reply.map(|place| identity_at(words, place)),
    }
}

pub fn answers_a_tool_call(message: &RawValue) -> bool {
    message.get().contains("\"tool_use_id\"")
}

fn plain_string_prefix(original: &[u8]) -> Vec<u8> {
    [PLAIN_STRING_OPEN, original, b"}"].concat()
}

fn appended_tail(original: &[u8], injected: &[u8]) -> Option<Vec<u8>> {
    let tail = match original.first()? {
        b'[' => {
            let open = original.len().checked_sub(1)?;
            let grew = array_len(injected)? > array_len(original)?;
            (original.last() == Some(&b']')
                && grew
                && injected.len() > original.len()
                && injected.get(..open)? == original.get(..open)?)
            .then(|| injected[open..].to_vec())?
        }
        b'"' => injected
            .strip_prefix(plain_string_prefix(original).as_slice())?
            .to_vec(),
        _ => return None,
    };
    (tail.first() == Some(&b',') && tail.last() == Some(&b']')).then_some(tail)
}

pub fn capture(original: &[u8], injected: &[u8], reply: &ContinuedReply) -> Option<Captured> {
    let before = shape(original)?;
    let after = shape(injected)?.messages;
    if before.messages.len() != after.len() {
        return None;
    }
    let index = after.iter().rposition(|m| is_user(m))?;
    let (os, oe) = content_span(original, before.messages[index])?;
    let (is, ie) = content_span(injected, after[index])?;
    let tail = Bytes::from(appended_tail(&original[os..oe], &injected[is..ie])?);
    let words = identity(before.messages[index])?;
    let found_by = found_by(&before, index, words, reply);
    let block = InjectedBlocks {
        identity: words,
        tail,
    };
    Some(Captured {
        blocks: [found_by.words, found_by.exact, found_by.after_reply]
            .into_iter()
            .flatten()
            .map(|identity| block.at(identity))
            .collect(),
        attempt: before.continued().map(|_| Attempt {
            words,
            exact: found_by.exact,
            after_reply: found_by.after_reply,
            block,
            answer: AwaitedAnswer::default(),
        }),
    })
}

fn with_tail(content: &[u8], tail: &[u8]) -> Option<Vec<u8>> {
    match content.first()? {
        b'[' if content.len() > 2 && content.last() == Some(&b']') => {
            Some([&content[..content.len() - 1], tail].concat())
        }
        b'"' => Some([plain_string_prefix(content).as_slice(), tail].concat()),
        _ => None,
    }
}

pub fn splice_all(
    body: &[u8],
    records: &HashMap<u64, InjectedBlocks>,
    unanswered: Option<&Attempt>,
) -> Option<Spliced> {
    let parsed = shape(body)?;
    let plan = plan(&parsed, records, unanswered);
    let mut out = Spliced {
        continuation: parsed.continued().is_some(),
        settled: plan.settled,
        sent_bare: plan.sent_bare,
        tried_again: plan.tried_again,
        ..Spliced::default()
    };
    let mut cursor = 0;
    for (index, block) in plan.blocks {
        let Some((start, end)) = content_span(body, parsed.messages[index]) else {
            continue;
        };
        let Some(rebuilt) = with_tail(&body[start..end], block.tail()) else {
            continue;
        };
        out.body.extend_from_slice(&body[cursor..start]);
        out.body.extend_from_slice(&rebuilt);
        cursor = end;
        out.message_indices.push(index);
    }
    out.body.extend_from_slice(&body[cursor..]);
    Some(out)
}
