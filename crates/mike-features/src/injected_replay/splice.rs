use std::borrow::Cow;
use std::collections::HashMap;

use bytes::Bytes;
use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use super::place::{
    History, ReplyCounts, Sent, after_message, after_replies, identity_at, short_hash,
};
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
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Spliced {
    pub body: Vec<u8>,
    pub message_indices: Vec<usize>,
    pub continuation: bool,
    pub settled: Vec<InjectedBlocks>,
    pub sent_bare: Vec<u64>,
}

#[derive(Deserialize)]
struct MessagesShape<'a> {
    #[serde(borrow, default)]
    messages: Vec<&'a RawValue>,
    #[serde(borrow, default)]
    thread: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct ThreadShape<'a> {
    #[serde(borrow, default, rename = "type")]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    previous_message_id: Option<Cow<'a, str>>,
}

impl<'a> MessagesShape<'a> {
    fn continued(&self) -> Option<ThreadShape<'a>> {
        self.thread
            .and_then(|t| serde_json::from_str::<ThreadShape<'_>>(t.get()).ok())
            .filter(|t| t.kind.as_deref() == Some("continue"))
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

fn has_role(message: &RawValue, role: &str) -> bool {
    serde_json::from_str::<MessageShape<'_>>(message.get())
        .ok()
        .and_then(|m| m.role)
        .is_some_and(|r| r == role)
}

fn is_user(message: &RawValue) -> bool {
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

fn identity(message: &RawValue) -> Option<u64> {
    let mut value: Value = serde_json::from_str(message.get()).ok()?;
    content_as_blocks(&mut value);
    strip_cache_control(&mut value);
    Some(short_hash(&serde_json::to_vec(&value).ok()?))
}

fn history_before<'a>(parsed: &MessagesShape<'a>, index: usize) -> History<'a> {
    let mut history = History::default();
    for message in &parsed.messages[..index] {
        if has_role(message, "assistant") {
            history.answered_with(message);
        }
    }
    history
}

fn places_sent(
    parsed: &MessagesShape<'_>,
    index: usize,
    reply: &ContinuedReply,
    counts: &ReplyCounts,
) -> Vec<u64> {
    let Some(thread) = parsed.continued() else {
        return vec![history_before(parsed, index).place()];
    };
    let Some(id) = thread.previous_message_id else {
        return Vec::new();
    };
    let in_a_full_resend = reply
        .value()
        .zip(counts.up_to(&id))
        .map(|(reply, count)| after_replies(Some(reply), count));
    std::iter::once(after_message(&id))
        .chain(in_a_full_resend)
        .collect()
}

pub fn sent(body: &[u8]) -> Option<Sent> {
    let parsed = shape(body)?;
    let replies = history_before(&parsed, parsed.messages.len()).replies();
    Some(match parsed.continued() {
        Some(thread) => Sent::Continuation {
            previous_message_id: thread.previous_message_id?.into_owned(),
            replies,
        },
        None => Sent::WholeConversation { replies },
    })
}

fn answers_a_tool_call(message: &RawValue) -> bool {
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

pub fn capture(
    original: &[u8],
    injected: &[u8],
    reply: &ContinuedReply,
    counts: &ReplyCounts,
) -> Vec<InjectedBlocks> {
    captured(original, injected, reply, counts).unwrap_or_default()
}

fn captured(
    original: &[u8],
    injected: &[u8],
    reply: &ContinuedReply,
    counts: &ReplyCounts,
) -> Option<Vec<InjectedBlocks>> {
    let before = shape(original)?;
    let after = shape(injected)?.messages;
    if before.messages.len() != after.len() {
        return None;
    }
    let index = after.iter().rposition(|m| is_user(m))?;
    let (os, oe) = content_span(original, before.messages[index])?;
    let (is, ie) = content_span(injected, after[index])?;
    let tail = Bytes::from(appended_tail(&original[os..oe], &injected[is..ie])?);
    let anywhere = identity(before.messages[index])?;
    let here = places_sent(&before, index, reply, counts)
        .into_iter()
        .map(|place| identity_at(anywhere, place));
    Some(
        std::iter::once(anywhere)
            .chain(here)
            .map(|identity| InjectedBlocks {
                identity,
                tail: tail.clone(),
            })
            .collect(),
    )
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

struct Edit<'r> {
    index: usize,
    start: usize,
    end: usize,
    tail: &'r [u8],
}

fn edit_with<'r>(
    body: &[u8],
    message: &RawValue,
    index: usize,
    record: &'r InjectedBlocks,
) -> Option<Edit<'r>> {
    let (start, end) = content_span(body, message)?;
    Some(Edit {
        index,
        start,
        end,
        tail: &record.tail,
    })
}

struct Fallback<'r> {
    settled: Option<InjectedBlocks>,
    edit: Edit<'r>,
}

#[derive(Default)]
struct Plan<'r> {
    placed: HashMap<u64, (u64, Edit<'r>)>,
    unplaced: HashMap<u64, Fallback<'r>>,
    sent_bare: Vec<u64>,
}

impl<'r> Plan<'r> {
    fn decide(mut self) -> (Vec<Edit<'r>>, Vec<InjectedBlocks>) {
        for (anywhere, _) in self.placed.values() {
            self.unplaced.remove(anywhere);
        }
        let mut edits: Vec<_> = self.placed.into_values().map(|(_, edit)| edit).collect();
        let mut settled = Vec::new();
        for fallback in self.unplaced.into_values() {
            settled.extend(fallback.settled);
            edits.push(fallback.edit);
        }
        edits.sort_by_key(|e| e.start);
        (edits, settled)
    }
}

fn plan_edits<'r>(
    body: &[u8],
    parsed: &MessagesShape<'_>,
    records: &'r HashMap<u64, InjectedBlocks>,
) -> Plan<'r> {
    let newest = parsed.messages.iter().rposition(|m| is_user(m));
    let thread = parsed.continued();
    let after_id = thread
        .as_ref()
        .and_then(|t| t.previous_message_id.as_deref())
        .map(after_message);
    let mut history = History::default();
    let mut plan = Plan::default();
    for (index, message) in parsed.messages.iter().enumerate() {
        if has_role(message, "assistant") {
            history.answered_with(message);
        }
        let Some(anywhere) = is_user(message).then(|| identity(message)).flatten() else {
            continue;
        };
        let place = match thread {
            Some(_) => after_id,
            None => Some(history.place()),
        };
        let here = place.and_then(|place| records.get(&identity_at(anywhere, place)));
        if let Some(record) = here {
            let edit = edit_with(body, message, index, record);
            plan.placed
                .extend(edit.map(|edit| (record.identity, (anywhere, edit))));
        } else if let Some(record) = records.get(&anywhere) {
            let is_past = thread.is_none() && Some(index) != newest;
            if is_past || answers_a_tool_call(message) {
                let settled = place.filter(|_| is_past).map(|place| InjectedBlocks {
                    identity: identity_at(anywhere, place),
                    tail: record.tail.clone(),
                });
                let edit = edit_with(body, message, index, record);
                plan.unplaced
                    .extend(edit.map(|edit| (anywhere, Fallback { settled, edit })));
            } else {
                plan.sent_bare.push(anywhere);
            }
        }
    }
    plan
}

pub fn splice_all(body: &[u8], records: &HashMap<u64, InjectedBlocks>) -> Option<Spliced> {
    let parsed = shape(body)?;
    let mut out = Spliced {
        continuation: parsed.continued().is_some(),
        ..Spliced::default()
    };
    let mut plan = plan_edits(body, &parsed, records);
    out.sent_bare = std::mem::take(&mut plan.sent_bare);
    let (edits, settled) = plan.decide();
    out.settled = settled;
    let mut cursor = 0;
    for edit in edits {
        let Some(rebuilt) = with_tail(&body[edit.start..edit.end], edit.tail) else {
            continue;
        };
        out.body.extend_from_slice(&body[cursor..edit.start]);
        out.body.extend_from_slice(&rebuilt);
        cursor = edit.end;
        out.message_indices.push(edit.index);
    }
    out.body.extend_from_slice(&body[cursor..]);
    Some(out)
}
