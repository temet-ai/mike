use serde_json::{Value, json};

use crate::llm::decisions::operator_text::typed_by_operator;
use crate::llm::decisions::trace::SourceRef;
use crate::wire::genuine::PromptAuthor;

const STANDS_ALONE_CHARS: usize = 200;
pub const MAY_OVERLAP: &str = "It arrived as the answer ended, within two seconds of it or before. The author may have written it before reading the answer.";

#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Exchange {
    pub turn_id: i64,
    pub message_id: Option<i64>,
    pub message_turn_id: Option<i64>,
    pub asked_by: Option<String>,
    pub message_by: Option<String>,
    pub request: String,
    pub answer: Option<String>,
    pub missing: Option<String>,
    pub last_words: Option<String>,
    pub earlier_turn_id: Option<i64>,
    pub earlier_request: Option<String>,
    pub before_turn_id: Option<i64>,
    pub answer_before: Option<String>,
    pub later_turns: i32,
    pub later_turn_id: Option<i64>,
    pub later_answer: Option<String>,
    pub may_overlap: bool,
    pub is_open: bool,
    pub is_left_out: bool,
    pub reply_is_elsewhere: bool,
}

impl Exchange {
    pub fn asker(&self) -> PromptAuthor {
        match self.asked_by.as_deref() {
            Some("launcher") => PromptAuthor::Launcher,
            _ => PromptAuthor::Person,
        }
    }

    pub fn closing(&self) -> Closing<'_> {
        Closing {
            answer: self.answer.as_deref(),
            missing: self.missing.as_deref(),
            last_words: self.last_words.as_deref(),
        }
    }

    pub fn turn(&self) -> Turn<'_> {
        Turn {
            request: &self.request,
            closing: self.closing(),
            asked_by: self.asker(),
            exchange: Some(self),
        }
    }

    pub fn message_author(&self) -> Option<PromptAuthor> {
        match self.message_by.as_deref()? {
            "operator" => Some(PromptAuthor::Person),
            "launcher" => Some(PromptAuthor::Launcher),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Closing<'a> {
    pub answer: Option<&'a str>,
    pub missing: Option<&'a str>,
    pub last_words: Option<&'a str>,
}

impl<'a> Closing<'a> {
    pub fn answered(answer: &'a str) -> Self {
        Self {
            answer: Some(answer),
            ..Self::default()
        }
    }

    pub fn final_answer(&self) -> Option<&'a str> {
        self.answer.filter(|answer| !answer.trim().is_empty())
    }

    pub fn said_while_working(&self) -> Option<&'a str> {
        let words = self.last_words.filter(|words| !words.trim().is_empty());
        words.filter(|_| self.final_answer().is_none())
    }

    pub fn why_there_is_none(&self) -> &'static str {
        match self.missing {
            Some("still_working") => {
                "it was still working with its tools when the next message came"
            }
            Some("cut_off") => "it was cut off before it finished",
            Some("said_nothing") => "it ended without saying anything",
            _ => "none was captured",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Reply<'a> {
    pub text: &'a str,
    pub by: PromptAuthor,
}

#[derive(Debug, Clone, Copy)]
pub struct Turn<'a> {
    pub request: &'a str,
    pub closing: Closing<'a>,
    pub asked_by: PromptAuthor,
    pub exchange: Option<&'a Exchange>,
}

fn by_a_program(author: PromptAuthor) -> bool {
    author == PromptAuthor::Launcher
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Beside<'a> {
    key: &'static str,
    turn_id: i64,
    text: &'a str,
}

fn beside<'a>(
    key: &'static str,
    turn_id: Option<i64>,
    text: Option<&'a str>,
) -> Option<Beside<'a>> {
    let text = text.map(str::trim).filter(|text| !text.is_empty())?;
    turn_id.map(|turn_id| Beside { key, turn_id, text })
}

fn before_the_request<'a>(turn: &Turn<'a>) -> impl Iterator<Item = Beside<'a>> {
    let is_short = turn.request.chars().count() < STANDS_ALONE_CHARS;
    let exchange = turn.exchange.filter(|_| is_short);
    let earlier = exchange.and_then(|exchange| {
        let request = exchange.earlier_request.as_deref();
        beside("earlier_request", exchange.earlier_turn_id, request)
    });
    let before = exchange.and_then(|exchange| {
        let answer = exchange.answer_before.as_deref();
        beside("answer_before_the_request", exchange.before_turn_id, answer)
    });
    earlier.into_iter().chain(before)
}

fn after_the_turn<'a>(turn: &Turn<'a>) -> Option<Beside<'a>> {
    let exchange = turn.exchange.filter(|exchange| exchange.later_turns > 0)?;
    let answer = exchange.later_answer.as_deref();
    beside("assistant_last_message", exchange.later_turn_id, answer)
}

pub fn turns_before(turn: &Turn<'_>) -> Vec<i64> {
    let mut turns: Vec<i64> = before_the_request(turn).map(|one| one.turn_id).collect();
    turns.dedup();
    turns
}

pub fn turns_around(turn: &Turn<'_>) -> Vec<i64> {
    let mut turns = turns_before(turn);
    turns.extend(after_the_turn(turn).map(|one| one.turn_id));
    turns.extend(turn.exchange.and_then(|exchange| exchange.message_turn_id));
    turns
}

pub fn sources(turns: impl IntoIterator<Item = i64>) -> Vec<SourceRef> {
    turns
        .into_iter()
        .map(|turn| SourceRef {
            kind: "turn",
            id: turn.to_string(),
            revision: None,
            happened_at: None,
            available_at: None,
        })
        .collect()
}

pub fn request_state(turn: &Turn<'_>) -> Value {
    let key = if by_a_program(turn.asked_by) {
        "program_request"
    } else {
        "operator_request"
    };
    let mut state = json!({});
    state[key] = Value::from(turn.request);
    for one in before_the_request(turn) {
        state[one.key] = Value::from(one.text);
    }
    state
}

pub fn with_turn_end(mut state: Value, closing: &Closing<'_>) -> Value {
    if let Some(answer) = closing.final_answer() {
        state["assistant_turn_end"] = Value::from(answer);
        return state;
    }
    state["why_there_is_no_final_answer"] = Value::from(closing.why_there_is_none());
    if let Some(words) = closing.said_while_working() {
        state["assistant_said_while_working"] = Value::from(words);
    }
    state
}

pub fn reply_state(turn: &Turn<'_>, reply: &Reply<'_>) -> Value {
    let mut state = with_turn_end(request_state(turn), &turn.closing);
    if let Some(last) = after_the_turn(turn) {
        state[last.key] = Value::from(last.text);
    }
    let key = if by_a_program(reply.by) {
        "program_next_message"
    } else {
        "operator_next_message"
    };
    if turn.exchange.is_some_and(|exchange| exchange.may_overlap) {
        state["how_the_next_message_came"] = Value::from(MAY_OVERLAP);
    }
    state["next_message_repeats_the_request"] = Value::Bool(repeats(turn.request, reply.text));
    state[key] = Value::from(reply.text);
    state
}

fn repeats(request: &str, next: &str) -> bool {
    let request = typed_by_operator(request).unwrap_or_else(|| request.trim().to_owned());
    next.trim() == request
}

#[cfg(test)]
#[path = "exchange_tests.rs"]
mod tests;
