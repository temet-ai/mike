use chrono::{DateTime, Utc};

use crate::analysis::exchange::Closing;
use crate::wire::genuine::PromptAuthor;

pub const INPUT_BUILDER_V2_0: &str = "judge-input-v2.0";
pub const INPUT_BUILDER_V2: &str = "judge-input-v2.1";
pub const INPUT_BUILDER_V2_FINAL: &str = "judge-input-v2.3-final-answer";
pub const INPUT_BUILDER_V2_PROGRAM: &str = "judge-input-v2.3-program";
pub const INPUT_BUILDER_V2_SLICES: &str = "judge-input-v2.3+slices";
pub const INPUT_BUILDER_R3: &str = "judge-input-r3";

#[derive(Debug, Clone, PartialEq)]
pub struct JudgeTurnContext {
    pub turn_id: i64,
    pub session_id: i64,
    pub asker: PromptAuthor,
    pub user_prompt: String,
    pub final_answer: Option<String>,
    pub missing_answer: Option<String>,
    pub last_words: Option<String>,
    pub tool_call_count: i32,
    pub tool_error_count: i32,
    pub next_genuine_request_id: Option<i64>,
    pub next_genuine_text: Option<String>,
    pub next_genuine_at: Option<DateTime<Utc>>,
    pub closed_at: DateTime<Utc>,
    pub stopped: Stopped,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stopped {
    pub aborted: bool,
    pub interrupted: bool,
}

impl JudgeTurnContext {
    pub fn closing(&self) -> Closing<'_> {
        Closing {
            answer: self.final_answer.as_deref(),
            missing: self.missing_answer.as_deref(),
            last_words: self.last_words.as_deref(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct JudgeInput {
    pub turn_id: i64,
    pub text: String,
    pub builder_version: &'static str,
    pub as_of: DateTime<Utc>,
    pub next_genuine_request_id: Option<i64>,
}

pub fn builder_for(version: &str) -> Option<&'static str> {
    match version {
        INPUT_BUILDER_V2_0 => Some(INPUT_BUILDER_V2_0),
        INPUT_BUILDER_V2 => Some(INPUT_BUILDER_V2),
        INPUT_BUILDER_V2_FINAL => Some(INPUT_BUILDER_V2_FINAL),
        _ => None,
    }
}

fn answer_in_words(closing: &Closing<'_>) -> String {
    if let Some(answer) = closing.final_answer() {
        return format!("ASSISTANT'S FINAL ANSWER:\n{answer}");
    }
    let words = closing.said_while_working().unwrap_or("(nothing)");
    format!(
        "ASSISTANT'S FINAL ANSWER:\n(none: {why})\n\n\
         WHAT IT LAST SAID WHILE IT WORKED (not an answer):\n{words}",
        why = closing.why_there_is_none(),
    )
}

struct Labels {
    request: &'static str,
    next: &'static str,
}

const OPERATOR_LABELS: Labels = Labels {
    request: "OPERATOR REQUEST (user prompt)",
    next: "OPERATOR'S NEXT GENUINE MESSAGE (automated events removed)",
};

const PROGRAM_LABELS: Labels = Labels {
    request: "PROGRAM'S BRIEF OR PROMPT (written by the program that runs this session, not a person)",
    next: "THE PROGRAM'S NEXT PROMPT (its reaction: review findings, failed checks, reminders)",
};

fn labels_and_builder(asker: PromptAuthor) -> (&'static Labels, &'static str) {
    match asker {
        PromptAuthor::Launcher => (&PROGRAM_LABELS, INPUT_BUILDER_V2_PROGRAM),
        _ => (&OPERATOR_LABELS, INPUT_BUILDER_V2_FINAL),
    }
}

pub fn build_judge_input_v2(ctx: &JudgeTurnContext) -> JudgeInput {
    let prompt = &ctx.user_prompt;
    let answer = answer_in_words(&ctx.closing());
    let next = ctx.next_genuine_text.as_deref().unwrap_or("(none)");
    let (labels, builder_version) = labels_and_builder(ctx.asker);
    let text = format!(
        "{request}:\n\
         {prompt}\n\
         \n\
         {answer}\n\
         \n\
         TOOL USE SUMMARY:\n\
         tool_call_count = {calls}\n\
         tool_error_count = {errors}\n\
         \n\
         {next_label}:\n\
         {next}",
        request = labels.request,
        next_label = labels.next,
        calls = ctx.tool_call_count,
        errors = ctx.tool_error_count,
    );
    JudgeInput {
        turn_id: ctx.turn_id,
        text,
        builder_version,
        as_of: ctx.closed_at,
        next_genuine_request_id: ctx.next_genuine_request_id,
    }
}
