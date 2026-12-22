use serde_json::{Value, json};

use crate::analysis::judge::{truncate_chars, truncate_chars_tail};
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::wire::genuine::PromptAuthor;

const OPERATOR_REQUEST: &str = "operator_request";
const OPERATOR_NEXT_MESSAGE: &str = "operator_next_message";
const PROGRAM_REQUEST: &str = "program_request";
const PROGRAM_NEXT_MESSAGE: &str = "program_next_message";

const REQUEST_CHARS: usize = 1_000;
const TURN_END_CHARS: usize = 3_000;
const NEXT_CHARS: usize = 2_000;

#[derive(Debug, Clone, Copy)]
pub struct TurnFacts<'a> {
    pub turn_id: i64,
    pub session_id: Option<i64>,
    pub asker: PromptAuthor,
    pub request: &'a str,
    pub assistant_text: &'a str,
    pub tool_call_count: i32,
    pub tool_error_count: i32,
    pub next_message: Option<&'a str>,
}

impl TurnFacts<'_> {
    pub fn asked_by_a_program(&self) -> bool {
        self.asker == PromptAuthor::Launcher
    }

    pub fn next_prompt(&self) -> Option<String> {
        let next = self.next_message?;
        typed_by_operator(next).or_else(|| {
            let whole = next.trim();
            (self.asked_by_a_program() && !whole.is_empty()).then(|| whole.to_owned())
        })
    }

    fn keys(&self) -> (&'static str, &'static str) {
        if self.asked_by_a_program() {
            (PROGRAM_REQUEST, PROGRAM_NEXT_MESSAGE)
        } else {
            (OPERATOR_REQUEST, OPERATOR_NEXT_MESSAGE)
        }
    }
}

pub fn state(facts: &TurnFacts<'_>, with_next: bool) -> Value {
    let (request, next_message) = facts.keys();
    let mut state = json!({});
    state[request] = Value::from(truncate_chars(facts.request, REQUEST_CHARS));
    state["assistant_turn_end"] =
        Value::from(truncate_chars_tail(facts.assistant_text, TURN_END_CHARS));
    if let (true, Some(next)) = (with_next, facts.next_prompt()) {
        state["next_message_repeats_the_request"] = Value::Bool(repeats(facts.request, &next));
        state[next_message] = Value::String(truncate_chars(&next, NEXT_CHARS).to_owned());
    }
    state
}

fn repeats(request: &str, next: &str) -> bool {
    let request = typed_by_operator(request).unwrap_or_else(|| request.trim().to_owned());
    next.trim() == request
}
