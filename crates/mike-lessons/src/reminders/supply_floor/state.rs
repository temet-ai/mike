use serde_json::{Map, Value, json};

use super::{Candidate, Context};
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::llm::decisions::text::{head_chars, tail_chars};
use crate::memory_keeper::resolve_text::typed_words;
use crate::wire::manifest::sha256_hex;

const TASK_END_CHARS: usize = 1_500;
const MIDDLE_CUT: &str = "\n[the middle of the task is cut here]\n";
const LESSON_CHARS: usize = 700;

pub fn state(context: &str, earlier: &PromptContext, lessons: &[Candidate<'_>]) -> Value {
    let by_id: Map<String, Value> = lessons
        .iter()
        .map(|lesson| {
            (
                lesson.id.to_string(),
                json!({ "kind": lesson.kind, "text": head_chars(lesson.text, LESSON_CHARS) }),
            )
        })
        .collect();
    let mut state = json!({
        "task": both_ends(&typed_words(context)),
        "lessons": by_id,
    });
    if !earlier.earlier_ask.is_empty() {
        state["earlier_ask"] = json!(earlier.earlier_ask);
    }
    if !earlier.last_action.is_empty() {
        state["last_assistant_action"] = json!(earlier.last_action);
    }
    state
}

pub fn both_ends(task: &str) -> String {
    if task.chars().count() <= 2 * TASK_END_CHARS {
        return task.to_owned();
    }
    format!(
        "{}{MIDDLE_CUT}{}",
        head_chars(task, TASK_END_CHARS),
        tail_chars(task, TASK_END_CHARS)
    )
}

pub fn asked_about(context: &Context<'_>, lesson: &Candidate<'_>) -> Option<String> {
    (lesson.situational && !lesson.topic_line).then(|| {
        let asked = json!([
            context.text,
            context.earlier.earlier_ask,
            context.earlier.last_action,
            lesson.text
        ]);
        sha256_hex(asked.to_string().as_bytes())
    })
}
