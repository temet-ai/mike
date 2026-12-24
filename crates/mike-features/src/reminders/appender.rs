use serde_json::{Value, json};

use crate::wire::manifest::ByteRange;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppendRefusal {
    NoUserTurn,
    Unspliceable,
}

pub(crate) fn append_block_to_last_user_message(
    body_bytes: &[u8],
    reminder_text: &str,
) -> Result<Vec<u8>, AppendRefusal> {
    let (last_user_idx, content_shape) =
        last_user_target(body_bytes, reminder_text).ok_or(AppendRefusal::NoUserTurn)?;
    let block_bytes = serde_json::to_vec(&json!({
        "type": "text",
        "text": reminder_text,
    }))
    .map_err(|_| AppendRefusal::Unspliceable)?;
    let content_shape = content_shape.ok_or(AppendRefusal::Unspliceable)?;
    splice_block_into_content(body_bytes, last_user_idx, content_shape, &block_bytes)
        .ok_or(AppendRefusal::Unspliceable)
}

fn last_user_target(
    body_bytes: &[u8],
    reminder_text: &str,
) -> Option<(usize, Option<ContentKind>)> {
    if reminder_text.trim().is_empty() {
        return None;
    }
    let value: Value = serde_json::from_slice(body_bytes).ok()?;
    let messages = value.as_object()?.get("messages")?.as_array()?;

    let last_user_idx = messages
        .iter()
        .rposition(|m| m.get("role").and_then(Value::as_str) == Some("user"))?;
    let last_assistant_idx = messages
        .iter()
        .rposition(|m| m.get("role").and_then(Value::as_str) == Some("assistant"));
    if last_assistant_idx.is_some_and(|a| a > last_user_idx) {
        return None;
    }

    let content_shape = match messages[last_user_idx].get("content") {
        Some(Value::Array(items)) => Some(ContentKind::Blocks {
            empty: items.is_empty(),
        }),
        Some(Value::String(_)) => Some(ContentKind::PlainString),
        _ => None,
    };
    Some((last_user_idx, content_shape))
}

#[derive(Clone, Copy)]
enum ContentKind {
    Blocks { empty: bool },
    PlainString,
}

fn splice_into_plain_string(
    body_bytes: &[u8],
    content_span: ByteRange,
    block_bytes: &[u8],
) -> Option<Vec<u8>> {
    let original = body_bytes.get(content_span.start..content_span.end)?;
    if original.first() != Some(&b'"') {
        return None;
    }
    let mut out = Vec::with_capacity(body_bytes.len() + block_bytes.len() + 32);
    out.extend_from_slice(body_bytes.get(..content_span.start)?);
    out.extend_from_slice(br#"[{"type":"text","text":"#);
    out.extend_from_slice(original);
    out.extend_from_slice(b"},");
    out.extend_from_slice(block_bytes);
    out.push(b']');
    out.extend_from_slice(body_bytes.get(content_span.end..)?);
    Some(out)
}

fn splice_block_into_content(
    body_bytes: &[u8],
    target_idx: usize,
    content_shape: ContentKind,
    block_bytes: &[u8],
) -> Option<Vec<u8>> {
    let content_span = locate_content_span(body_bytes, target_idx)?;
    let content_is_empty = match content_shape {
        ContentKind::Blocks { empty } => empty,
        ContentKind::PlainString => {
            return splice_into_plain_string(body_bytes, content_span, block_bytes);
        }
    };
    let closing_bracket = content_span.end.checked_sub(1)?;
    if body_bytes.get(closing_bracket) != Some(&b']') {
        return None;
    }

    let mut out = Vec::with_capacity(body_bytes.len() + block_bytes.len() + 1);
    out.extend_from_slice(body_bytes.get(..closing_bracket)?);
    if !content_is_empty {
        out.push(b',');
    }
    out.extend_from_slice(block_bytes);
    out.extend_from_slice(body_bytes.get(closing_bracket..)?);
    Some(out)
}

fn locate_content_span(body_bytes: &[u8], target_idx: usize) -> Option<ByteRange> {
    #[derive(serde::Deserialize)]
    struct MessagesShape<'a> {
        #[serde(borrow, default)]
        messages: Vec<&'a serde_json::value::RawValue>,
    }
    #[derive(serde::Deserialize)]
    struct ContentShape<'a> {
        #[serde(borrow)]
        content: &'a serde_json::value::RawValue,
    }

    let parsed: MessagesShape<'_> = serde_json::from_slice(body_bytes).ok()?;
    let msg_text: &str = parsed.messages.get(target_idx)?.get();
    let content_shape: ContentShape<'_> = serde_json::from_str(msg_text).ok()?;
    let content_text: &str = content_shape.content.get();

    let base = body_bytes.as_ptr() as usize;
    let start = (content_text.as_ptr() as usize).checked_sub(base)?;
    let end = start.checked_add(content_text.len())?;
    (end <= body_bytes.len()).then_some(ByteRange { start, end })
}

pub fn payload_present_in_new_user_messages(body_bytes: &[u8], reminder_text: &str) -> bool {
    texts_in_new_user_messages(body_bytes)
        .iter()
        .any(|text| text == reminder_text)
}

pub fn texts_in_new_user_messages(body_bytes: &[u8]) -> Vec<String> {
    let Ok(value) = serde_json::from_slice::<Value>(body_bytes) else {
        return Vec::new();
    };
    let role =
        |message: &Value, role: &str| message.get("role").and_then(Value::as_str) == Some(role);
    value
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flat_map(|messages| messages.iter().rev())
        .take_while(|message| !role(message, "assistant"))
        .filter(|message| role(message, "user"))
        .filter_map(|message| message.get("content")?.as_array())
        .flatten()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|block| Some(block.get("text")?.as_str()?.to_owned()))
        .collect()
}
