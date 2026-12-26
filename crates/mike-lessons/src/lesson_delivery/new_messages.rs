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
    let has_a_line = LINE_MARKERS
        .iter()
        .any(|marker| find(body, marker.as_bytes()).is_some());
    if !has_a_line || ThreadLink::from_body(body).is_some_and(|link| link.continues()) {
        return Cow::Borrowed(body);
    }
    let Ok(conversation) = serde_json::from_slice::<Conversation<'_>>(body) else {
        return Cow::Borrowed(body);
    };
    let Some(answered) = conversation
        .messages
        .iter()
        .rposition(|message| role_of(message) == Some("assistant"))
    else {
        return Cow::Borrowed(body);
    };
    let new: Vec<&str> = conversation.messages[answered + 1..]
        .iter()
        .map(|message| message.get())
        .collect();
    Cow::Owned(format!(r#"{{"messages":[{}]}}"#, new.join(",")).into_bytes())
}

#[cfg(test)]
#[path = "new_messages_tests.rs"]
mod new_messages_tests;
