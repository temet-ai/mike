use serde_json::{Value, json};

use crate::api::lesson_delivery::{ForPromptRequest, for_prompt};
use crate::conversation::NO_REPLY;
use crate::lessons_settings::RecallOverlay;
use crate::llm::decisions::asked_for::{self, AskedFor};
use crate::recall_injector::{
    RecallInjectionRequest, RecallInjectorConfig, RecallOutcome, apply_recall_injection_with,
};
use crate::reminders::formatter::build_lessons_reminder_text;
use crate::state::AppState;
use crate::state::lesson_hooks::{PromptAsk, PromptContext};

pub async fn context(state: &AppState, ask: PromptAsk<'_>) -> Option<PromptContext> {
    let request = ForPromptRequest::of_proxied_session(&ask);
    let asked_for = AskedFor::Request(ask.request_id);
    let answer = asked_for::within(asked_for, for_prompt(state, ask.session, request)).await;
    let recalled = asked_for::within(asked_for, recalled(state, &ask)).await;
    let told: Vec<(String, String)> = answer
        .lessons
        .iter()
        .map(|lesson| (lesson.kind.clone(), lesson.text.clone()))
        .collect();
    let topics = if answer.topic_catalog.is_some() {
        answer.memory_topics
    } else {
        Vec::new()
    };
    let text: Vec<String> = [
        build_lessons_reminder_text(&told),
        answer.topic_catalog,
        answer.memory_keeper,
        recalled,
    ]
    .into_iter()
    .flatten()
    .collect();
    (!text.is_empty()).then(|| PromptContext {
        text: text.join("\n"),
        lessons: answer.lessons.iter().map(|lesson| lesson.id).collect(),
        topics,
        cards: answer.memory_keeper_hash.into_iter().collect(),
    })
}

async fn recalled(state: &AppState, ask: &PromptAsk<'_>) -> Option<String> {
    let body = json!({"messages": [
        {"role": "assistant", "content": [{"type": "text", "text": ask.last_answer?}]},
        {"role": "user", "content": [{"type": "text", "text": ask.prompt}]},
    ]});
    let raw = serde_json::to_vec(&body).ok()?;
    let session = ask.session.to_string();
    let settings = state.in_force.settings();
    let outcome = apply_recall_injection_with(
        RecallInjectionRequest {
            raw: &raw,
            project_id: state
                .session_places
                .place(&session)
                .map(|place| place.project_id),
            persist: &state.persist,
            snapshot: &state.lesson_cache.load(),
            cfg: &RecallInjectorConfig {
                enabled: state.in_force.toggles().recall_injector,
                max_lessons_per_topic: settings
                    .features
                    .get::<RecallOverlay>()
                    .max_lessons_per_topic,
            },
            request_id: ask.request_id,
            session_id: &session,
            push_deps: &state.push_deps(),
        },
        state.decision_env().as_ref(),
        &NO_REPLY,
    )
    .await;
    let RecallOutcome::Injected { new_body, .. } = outcome else {
        return None;
    };
    added_text(&new_body)
}

fn added_text(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let added: Vec<&str> = body
        .pointer("/messages/1/content")?
        .as_array()?
        .iter()
        .skip(1)
        .filter_map(|block| block.get("text")?.as_str())
        .collect();
    (!added.is_empty()).then(|| added.join("\n"))
}

#[cfg(test)]
#[path = "proxied_prompt_tests.rs"]
mod tests;
