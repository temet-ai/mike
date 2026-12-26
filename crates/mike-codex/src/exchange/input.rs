use serde::Deserialize;
use serde_json::{Value, json};

const CONTEXT_STARTS: [&str; 12] = [
    "# AGENTS.md instructions",
    "<environment_context",
    "<user_instructions",
    "<skill>",
    "<user_shell_command",
    "<user_action",
    "<turn_aborted",
    "<subagent_notification",
    "<codex_internal_context",
    "<model_switch",
    "<heartbeat",
    "<hook_prompt",
];
const IMAGE_TAGS: [&str; 2] = ["<image name=", "</image>"];
const IMAGE: &str = "[image]";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewInput {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub opens_thread: bool,
    pub prompt: Option<String>,
    pub prompt_item: Option<String>,
    pub last_answer: Option<String>,
    pub tool_outputs: Vec<ToolOutput>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolOutput {
    pub call_id: String,
    pub content: Value,
}

#[derive(Deserialize)]
struct Body {
    model: Option<String>,
    reasoning: Option<Reasoning>,
    #[serde(default)]
    input: Input,
}

#[derive(Deserialize)]
struct Reasoning {
    effort: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Input {
    Text(String),
    Items(Vec<Item>),
}

impl Default for Input {
    fn default() -> Self {
        Self::Items(Vec::new())
    }
}

#[derive(Deserialize)]
struct Item {
    id: Option<String>,
    #[serde(rename = "type", default)]
    kind: String,
    role: Option<String>,
    call_id: Option<String>,
    output: Option<Value>,
    content: Option<Content>,
    #[serde(rename = "internal_chat_message_metadata_passthrough")]
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
struct Metadata {
    turn_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Parts(Vec<Part>),
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type", default)]
    kind: String,
    text: Option<String>,
}

impl Item {
    fn is_model_output(&self) -> bool {
        self.role.as_deref() == Some("assistant")
            || self.kind == "reasoning"
            || self.kind.ends_with("_call")
            || self.kind.starts_with("compaction")
    }

    fn belongs_to(&self, turn: Option<&str>) -> bool {
        let own = self.metadata.as_ref().and_then(|m| m.turn_id.as_deref());
        match (own, turn) {
            (Some(own), Some(turn)) => own == turn,
            _ => true,
        }
    }

    fn answer_text(&self) -> Option<String> {
        if self.role.as_deref() != Some("assistant") {
            return None;
        }
        match self.content.as_ref()? {
            Content::Text(text) => Some(text.clone()),
            Content::Parts(parts) => Some(
                parts
                    .iter()
                    .filter_map(|part| part.text.as_deref())
                    .collect(),
            ),
            Content::Other(_) => None,
        }
    }

    fn typed_text(&self) -> Option<String> {
        if self.role.as_deref() != Some("user") {
            return None;
        }
        let texts = match self.content.as_ref()? {
            Content::Text(text) => typed(text).into_iter().collect(),
            Content::Parts(parts) => parts_text(parts),
            Content::Other(_) => Vec::new(),
        };
        (!texts.is_empty()).then(|| texts.join("\n"))
    }

    fn tool_output(self) -> Option<ToolOutput> {
        if !self.kind.ends_with("_output") {
            return None;
        }
        Some(ToolOutput {
            call_id: self.call_id?,
            content: readable(self.output.unwrap_or_default()),
        })
    }
}

fn typed(text: &str) -> Option<&str> {
    let text = text.trim();
    let written_by_codex = CONTEXT_STARTS.iter().any(|start| text.starts_with(start));
    (!text.is_empty() && !written_by_codex).then_some(text)
}

fn parts_text(parts: &[Part]) -> Vec<&str> {
    parts
        .iter()
        .filter_map(|part| match part.kind.as_str() {
            "input_image" => Some(IMAGE),
            _ => part
                .text
                .as_deref()
                .and_then(typed)
                .filter(|text| !IMAGE_TAGS.iter().any(|tag| text.starts_with(tag))),
        })
        .collect()
}

fn readable(output: Value) -> Value {
    let Value::Array(parts) = output else {
        return output;
    };
    parts
        .into_iter()
        .map(|mut part| match part.get_mut("text").map(Value::take) {
            Some(text) => json!({"type": "text", "text": text}),
            None => json!({"type": "text", "text": IMAGE}),
        })
        .collect()
}

pub fn read_new_input(body: &[u8], turn: Option<&str>) -> Result<NewInput, serde_json::Error> {
    let body: Body = serde_json::from_slice(body)?;
    let mut read = NewInput {
        model: body.model,
        effort: body.reasoning.and_then(|reasoning| reasoning.effort),
        ..NewInput::default()
    };
    let mut items = match body.input {
        Input::Text(text) => {
            read.opens_thread = true;
            read.prompt = typed(&text).map(str::to_owned);
            return Ok(read);
        }
        Input::Items(items) => items,
    };
    let answered = items.iter().rposition(Item::is_model_output);
    read.opens_thread = answered.is_none();
    let new = items.split_off(answered.map_or(0, |last| last + 1));
    read.last_answer = items.iter().rev().find_map(Item::answer_text);
    let mut prompts = Vec::new();
    for item in new.iter().filter(|item| item.belongs_to(turn)) {
        if let Some(text) = item.typed_text() {
            prompts.push(text);
            read.prompt_item.clone_from(&item.id);
        }
    }
    read.prompt = (!prompts.is_empty()).then(|| prompts.join("\n\n"));
    read.tool_outputs = new.into_iter().filter_map(Item::tool_output).collect();
    Ok(read)
}
