use mike_lessons::llm::decisions::text::head_chars;
use mike_lessons::types::ToolCall;
use serde_json::Value;

const CALL_CHARS: usize = 400;
const RESULT_CHARS: usize = 200;
const EXIT_CODE: &str = "Exit code ";
const ERROR_TAGS: [&str; 2] = ["<tool_use_error>", "</tool_use_error>"];
const TELLING_FIELDS: [&str; 9] = [
    "command",
    "file_path",
    "notebook_path",
    "path",
    "pattern",
    "url",
    "query",
    "skill",
    "subagent_type",
];

struct Answered {
    call_id: String,
    line: String,
    failed: bool,
}

#[derive(Default)]
struct Step {
    calls: Vec<String>,
    results: Vec<Answered>,
}

#[derive(Default)]
pub struct StepTexts {
    pub newest: String,
    pub since_prompt: String,
}

impl Step {
    fn text(&self, tells: impl Fn(&Answered) -> bool) -> String {
        let results = self.results.iter().filter(|result| tells(result));
        self.calls
            .iter()
            .chain(results.map(|result| &result.line))
            .filter(|line| !line.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn step_texts(body: &[u8], captured: &[ToolCall]) -> StepTexts {
    let steps = steps_since_prompt(body, captured);
    let all: Vec<String> = steps.iter().map(|step| step.text(|_| true)).collect();
    StepTexts {
        newest: steps
            .last()
            .map(|step| step.text(|result| result.failed))
            .unwrap_or_default(),
        since_prompt: all.join("\n"),
    }
}

fn steps_since_prompt(body: &[u8], captured: &[ToolCall]) -> Vec<Step> {
    let body: Value = serde_json::from_slice(body).unwrap_or_default();
    let messages = body["messages"].as_array().map_or(&[][..], Vec::as_slice);
    let mut steps = Vec::new();
    let mut results: Vec<Answered> = Vec::new();
    for message in messages.iter().rev() {
        if message["role"] == "user" {
            let answered: Vec<Answered> =
                blocks(message, "tool_result").map(answered_call).collect();
            if answered.is_empty() {
                break;
            }
            results.splice(0..0, answered);
            continue;
        }
        let calls: Vec<String> = blocks(message, "tool_use")
            .map(|call| call_text(call["name"].as_str().unwrap_or_default(), &call["input"]))
            .collect();
        if !calls.is_empty() {
            let results = std::mem::take(&mut results);
            steps.push(Step { calls, results });
        }
    }
    if !results.is_empty() {
        let calls = calls_answered(captured, &results);
        steps.push(Step { calls, results });
    }
    steps.reverse();
    steps
}

fn blocks<'a>(message: &'a Value, kind: &'a str) -> impl Iterator<Item = &'a Value> {
    message["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |block| block["type"] == kind)
}

fn answered_call(block: &Value) -> Answered {
    let text = match &block["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    };
    Answered {
        call_id: block["tool_use_id"].as_str().unwrap_or_default().to_owned(),
        line: telling_line(&text),
        failed: block["is_error"].as_bool().unwrap_or_default(),
    }
}

fn calls_answered(captured: &[ToolCall], results: &[Answered]) -> Vec<String> {
    captured
        .iter()
        .filter(|call| results.iter().any(|result| result.call_id == call.tool_id))
        .map(captured_call)
        .collect()
}

pub fn captured_call(call: &ToolCall) -> String {
    let input = serde_json::from_str(&call.input_json).unwrap_or_default();
    call_text(&call.name, &input)
}

fn call_text(name: &str, input: &Value) -> String {
    let told = TELLING_FIELDS
        .iter()
        .filter_map(|field| input[*field].as_str());
    let words: Vec<&str> = std::iter::once(name)
        .chain(told.flat_map(str::split_whitespace))
        .collect();
    head_chars(&words.join(" "), CALL_CHARS).to_owned()
}

fn telling_line(text: &str) -> String {
    let [opened, closed] = ERROR_TAGS;
    let line = text
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches(opened)
                .trim_end_matches(closed)
                .trim()
        })
        .find(|line| !line.is_empty() && !is_exit_code(line))
        .unwrap_or_default();
    head_chars(line, RESULT_CHARS).to_owned()
}

fn is_exit_code(line: &str) -> bool {
    line.strip_prefix(EXIT_CODE)
        .is_some_and(|code| !code.is_empty() && code.bytes().all(|byte| byte.is_ascii_digit()))
}
