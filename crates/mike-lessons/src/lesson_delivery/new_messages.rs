use std::borrow::Cow;

use serde::Deserialize;
use serde_json::value::RawValue;

use super::held::find;
use crate::conversation::role_of;
use crate::store::models::ThreadLink;

const LINE_MARKERS: [&str; 2] = [
    "recorded from earlier sessions in this project",
    "Project memory topic",
];

#[derive(Deserialize)]
struct Conversation<'a> {
    #[serde(borrow, default)]
    messages: Vec<&'a RawValue>,
}

pub fn new_messages(body: &[u8]) -> Cow<'_, [u8]> {
    answered(body).map_or(Cow::Borrowed(body), |(messages, answer)| {
        Cow::Owned(body_of(&messages[answer + 1..]))
    })
}

pub fn earlier_messages(body: &[u8]) -> Option<Vec<u8>> {
    answered(body).map(|(messages, answer)| body_of(&messages[..answer]))
}

fn answered(body: &[u8]) -> Option<(Vec<&RawValue>, usize)> {
    let has_a_line = LINE_MARKERS
        .iter()
        .any(|marker| find(body, marker.as_bytes()).is_some());
    if !has_a_line || ThreadLink::from_body(body).is_some_and(|link| link.continues()) {
        return None;
    }
    let conversation = serde_json::from_slice::<Conversation<'_>>(body).ok()?;
    let answer = conversation
        .messages
        .iter()
        .rposition(|message| role_of(message) == Some("assistant"))?;
    Some((conversation.messages, answer))
}

fn body_of(messages: &[&RawValue]) -> Vec<u8> {
    let messages: Vec<&str> = messages.iter().map(|message| message.get()).collect();
    format!(r#"{{"messages":[{}]}}"#, messages.join(",")).into_bytes()
}

#[cfg(test)]
#[path = "new_messages_tests.rs"]
mod new_messages_tests;
