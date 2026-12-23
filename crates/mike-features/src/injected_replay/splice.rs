use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use bytes::Bytes;
use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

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

fn short_hash(bytes: &[u8]) -> u64 {
    let digest = Sha256::digest(bytes);
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(first)
}

fn identity_at(identity: u64, place: u64) -> u64 {
    short_hash(&[identity.to_be_bytes(), place.to_be_bytes()].concat())
}

fn after_reply(reply: Option<&Value>) -> u64 {
    let mut said = String::from("reply:");
    let blocks = match reply.and_then(|r| r.get("content")) {
        Some(Value::String(text)) => return short_hash((said + &unspaced(text)).as_bytes()),
        Some(Value::Array(blocks)) => blocks.as_slice(),
        _ => &[],
    };
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => said.push_str(&unspaced(block["text"].as_str().unwrap_or_default())),
            Some("tool_use") => said.push_str(block["id"].as_str().unwrap_or_default()),
            _ => {}
        }
    }
    short_hash(said.as_bytes())
}

fn unspaced(text: &str) -> String {
    text.split_whitespace().collect()
}

fn after_message(id: &str) -> u64 {
    short_hash(format!("message:{id}").as_bytes())
}

fn after_history(messages: &[&RawValue]) -> u64 {
    let reply = messages
        .iter()
        .rfind(|m| has_role(m, "assistant"))
        .and_then(|m| serde_json::from_str::<Value>(m.get()).ok());
    after_reply(reply.as_ref())
}

fn place_sought(parsed: &MessagesShape<'_>, index: usize) -> Option<u64> {
    match parsed.continued() {
        Some(thread) => thread.previous_message_id.as_deref().map(after_message),
        None => Some(after_history(&parsed.messages[..index])),
    }
}

fn places_sent(parsed: &MessagesShape<'_>, index: usize, reply: &ContinuedReply) -> Vec<u64> {
    let in_a_full_resend = parsed
        .continued()
        .and_then(|_| reply.value())
        .map(|reply| after_reply(Some(reply)));
    place_sought(parsed, index)
        .into_iter()
        .chain(in_a_full_resend)
        .collect()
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

pub fn capture(original: &[u8], injected: &[u8], reply: &ContinuedReply) -> Vec<InjectedBlocks> {
    captured(original, injected, reply).unwrap_or_default()
}

fn captured(
    original: &[u8],
    injected: &[u8],
    reply: &ContinuedReply,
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
    let here = places_sent(&before, index, reply)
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

fn plan_edits<'r>(
    body: &[u8],
    parsed: &MessagesShape<'_>,
    records: &'r HashMap<u64, InjectedBlocks>,
) -> Vec<Edit<'r>> {
    let newest = parsed.messages.iter().rposition(|m| is_user(m));
    let whole = parsed.continued().is_none();
    let mut edits = Vec::new();
    let mut placed: HashSet<u64> = HashSet::new();
    let mut unplaced: HashMap<u64, Edit<'r>> = HashMap::new();
    for (index, message) in parsed.messages.iter().enumerate() {
        if !is_user(message) {
            continue;
        }
        let Some((anywhere, record)) =
            identity(message).and_then(|id| records.get(&id).map(|record| (id, record)))
        else {
            continue;
        };
        let here = place_sought(parsed, index)
            .and_then(|place| records.get(&identity_at(anywhere, place)));
        let is_past = whole && Some(index) != newest;
        if let Some(here) = here {
            placed.insert(anywhere);
            edits.extend(edit_with(body, message, index, here));
        } else if (is_past || answers_a_tool_call(message))
            && let Some(edit) = edit_with(body, message, index, record)
        {
            unplaced.insert(anywhere, edit);
        }
    }
    unplaced.retain(|identity, _| !placed.contains(identity));
    edits.extend(unplaced.into_values());
    edits.sort_by_key(|e| e.start);
    edits
}

pub fn splice_all(body: &[u8], records: &HashMap<u64, InjectedBlocks>) -> Option<Spliced> {
    let parsed = shape(body)?;
    let mut out = Spliced {
        continuation: parsed.continued().is_some(),
        ..Spliced::default()
    };
    let mut cursor = 0;
    for edit in plan_edits(body, &parsed, records) {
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
