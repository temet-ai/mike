use super::prior::{Prior, prior_context, text_of};
use super::signals::{Signals, same_prompt, signals};
use crate::store::models::ThreadLink;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Captured {
    pub prompts: Vec<String>,
    pub reply: String,
    pub scheduled: Vec<(String, String)>,
}

pub fn continues(body: &[u8]) -> bool {
    ThreadLink::from_body(body).is_some_and(|link| link.continues())
}

pub fn prior_with(body: &[u8], captured: &Captured) -> Prior {
    let mut prior = prior_context(body);
    if prior.user_message.is_empty()
        && let Some(previous) = captured.prompts.first()
    {
        previous.clone_into(&mut prior.user_message);
    }
    if prior.assistant_reply.is_empty() {
        captured.reply.clone_into(&mut prior.assistant_reply);
    }
    prior
}

pub fn signals_with(body: &[u8], text: &str, captured: &Captured) -> Signals {
    let mut found = signals(body, text);
    found.sent_before += captured
        .prompts
        .iter()
        .filter(|prompt| same_prompt(prompt, text))
        .count();
    if found.scheduled_by.is_none() {
        found.scheduled_by = captured
            .scheduled
            .iter()
            .find(|(_, prompt)| same_prompt(prompt, text))
            .map(|(tool, _)| tool.clone());
    }
    found
}

pub struct Arrival<'a> {
    pub session_db_id: i64,
    pub request_id: i64,
    pub body: &'a [u8],
}

pub async fn captured_before(
    persist: &PersistHandle,
    arrival: &Arrival<'_>,
    continued_reply: impl Future<Output = Option<serde_json::Value>>,
) -> Captured {
    if !continues(arrival.body) {
        return Captured::default();
    }
    let (prompts, scheduled, reply) = tokio::join!(
        persist.prompts_before(arrival.session_db_id, arrival.request_id),
        persist.scheduled_before(arrival.session_db_id, arrival.request_id),
        continued_reply,
    );
    Captured {
        prompts: read_or_none(prompts, arrival),
        reply: reply.as_ref().map(text_of).unwrap_or_default(),
        scheduled: read_or_none(scheduled, arrival),
    }
}

fn read_or_none<T>(read: Result<Vec<T>, PersistError>, arrival: &Arrival<'_>) -> Vec<T> {
    read.unwrap_or_else(|error| {
        tracing::warn!(
            request_id = arrival.request_id,
            %error,
            "a session's earlier turns could not be read; judging the text without them"
        );
        Vec::new()
    })
}

#[cfg(test)]
#[path = "captured_tests.rs"]
mod tests;
