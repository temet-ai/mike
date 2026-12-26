use serde::Deserialize;
use serde_json::value::RawValue;

use crate::lesson_delivery::held::find;
use crate::wire::system_reminder::{CLOSE, OPEN_PREFIX};

const HOOK_CONTEXT: &str = "hook additional context: ";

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientText {
    place: Place,
    text: String,
}

impl ClientText {
    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn has_a_line_at(&self, start: usize) -> bool {
        let before = &self.text[..start];
        let starts_a_line =
            before.is_empty() || before.ends_with('\n') || before.ends_with(HOOK_CONTEXT);
        let in_reminder = before.matches(OPEN_PREFIX).count() > before.matches(CLOSE).count();
        starts_a_line && (self.place == Place::System || in_reminder)
    }

    pub fn lines_after<'t>(&'t self, opening: &'t str) -> impl Iterator<Item = &'t str> {
        self.lines_around(opening).map(|(_, after)| after)
    }

    pub fn lines_around<'t>(
        &'t self,
        opening: &'t str,
    ) -> impl Iterator<Item = (&'t str, &'t str)> {
        self.text
            .match_indices(opening)
            .filter(|(start, _)| self.has_a_line_at(*start))
            .map(move |(start, _)| self.text.split_at(start))
            .map(move |(before, from)| (before.trim_end(), &from[opening.len()..]))
    }
}

pub fn client_texts(body: &[u8], marker: &str) -> Vec<ClientText> {
    if find(body, marker.as_bytes()).is_none() {
        return Vec::new();
    }
    let Ok(conversation) = serde_json::from_slice::<Conversation<'_>>(body) else {
        return Vec::new();
    };
    let mut texts = Vec::new();
    for message in conversation.messages {
        let place = match message.role {
            "user" => Place::User,
            "system" => Place::System,
            _ => continue,
        };
        if message.content.get().contains(marker) {
            texts.extend(
                texts_of(message.content)
                    .into_iter()
                    .map(|text| ClientText { place, text }),
            );
        }
    }
    texts
}

fn texts_of(content: &RawValue) -> Vec<String> {
    match serde_json::from_str::<Content>(content.get()) {
        Ok(Content::Text(text)) => vec![text],
        Ok(Content::Blocks(blocks)) => blocks
            .into_iter()
            .filter(|block| block.kind == "text")
            .filter_map(|block| block.text)
            .collect(),
        Err(_) => Vec::new(),
    }
}
