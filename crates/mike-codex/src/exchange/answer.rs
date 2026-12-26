use serde::Deserialize;
use serde_json::{Value, json};

const ITEM_DONE: &str = "response.output_item.done";
const FINAL_ANSWER: &str = "final_answer";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    pub blocks: Vec<AnswerBlock>,
    pub ends_on_commentary: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnswerBlock {
    Text {
        text: String,
        phase: Option<String>,
    },
    Call {
        id: String,
        name: String,
        input: Value,
        runs_here: bool,
    },
}

impl Answer {
    pub fn waits_for_tools(&self) -> bool {
        self.blocks.iter().any(|block| {
            matches!(
                block,
                AnswerBlock::Call {
                    runs_here: true,
                    ..
                }
            )
        })
    }
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type", default)]
    kind: String,
    item: Option<OutputItem>,
}

#[derive(Deserialize)]
struct OutputItem {
    #[serde(rename = "type", default)]
    kind: String,
    id: Option<String>,
    call_id: Option<String>,
    name: Option<String>,
    phase: Option<String>,
    arguments: Option<Value>,
    input: Option<Value>,
    action: Option<Value>,
    #[serde(default)]
    content: Vec<OutputPart>,
}

#[derive(Deserialize)]
struct OutputPart {
    text: Option<String>,
}

impl OutputItem {
    fn into_block(self) -> Option<AnswerBlock> {
        if self.kind == "message" {
            let text: String = self
                .content
                .into_iter()
                .filter_map(|part| part.text)
                .collect();
            let phase = self.phase;
            return (!text.is_empty()).then_some(AnswerBlock::Text { text, phase });
        }
        let tool = self.kind.strip_suffix("_call")?;
        let runs_here = self.call_id.is_some();
        Some(AnswerBlock::Call {
            id: self.call_id.or(self.id)?,
            name: self.name.unwrap_or_else(|| tool.to_owned()),
            input: call_input(self.arguments.or(self.input).or(self.action)),
            runs_here,
        })
    }
}

fn call_input(raw: Option<Value>) -> Value {
    match raw {
        Some(Value::String(text)) => match serde_json::from_str(&text) {
            Ok(object @ Value::Object(_)) => object,
            _ => json!({"input": text}),
        },
        Some(object @ Value::Object(_)) => object,
        Some(other) => json!({"input": other}),
        None => json!({}),
    }
}

pub fn read_answer(stream: &[u8]) -> Answer {
    let items: Vec<OutputItem> = stream
        .split(|byte| *byte == b'\n')
        .filter_map(|line| line.strip_prefix(b"data:"))
        .filter(|data| mentions(data, ITEM_DONE.as_bytes()))
        .filter_map(|data| serde_json::from_slice::<Event>(data).ok())
        .filter(|event| event.kind == ITEM_DONE)
        .filter_map(|event| event.item)
        .collect();
    Answer {
        ends_on_commentary: ends_on_commentary(&items),
        blocks: items
            .into_iter()
            .filter_map(OutputItem::into_block)
            .collect(),
    }
}

fn ends_on_commentary(items: &[OutputItem]) -> bool {
    let mut phases = items
        .iter()
        .filter(|item| item.kind == "message")
        .map(|item| item.phase.as_deref());
    let last = phases.clone().next_back().flatten();
    last.is_some() && !phases.any(|phase| phase == Some(FINAL_ANSWER))
}

fn mentions(data: &[u8], wanted: &[u8]) -> bool {
    data.windows(wanted.len()).any(|window| window == wanted)
}
