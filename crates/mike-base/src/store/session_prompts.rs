use std::num::NonZeroUsize;
use std::sync::Arc;

use lru::LruCache;
use tokio::sync::RwLock;
use tokio::time::timeout;
use uuid::Uuid;

use super::RequestStore;
use super::models::InterceptedRequest;
use super::persistence::PersistHandle;
use crate::state_store::REQUEST_PRIME_BUDGET;

const MAIN_LANE_ORIGINS: [&str; 2] = ["primary", "primary_first"];
const SESSIONS_HELD: usize = 1_024;
const PROMPTS_HELD: usize = 4;
const CHARS_HELD: usize = 8_192;

#[derive(Debug, Default, Clone)]
struct Held {
    newest_first: Vec<String>,
    with_saved: bool,
}

impl Held {
    fn newest(&self, limit: usize) -> Vec<String> {
        self.newest_first.iter().take(limit).cloned().collect()
    }
}

#[derive(Debug)]
pub struct SessionPrompts {
    by_session: LruCache<String, Held>,
}

impl Default for SessionPrompts {
    fn default() -> Self {
        let sessions = NonZeroUsize::new(SESSIONS_HELD).unwrap_or(NonZeroUsize::MIN);
        Self {
            by_session: LruCache::new(sessions),
        }
    }
}

impl SessionPrompts {
    fn of(&self, session_id: &str) -> Held {
        self.by_session
            .peek(session_id)
            .cloned()
            .unwrap_or_default()
    }

    fn hold(&mut self, session_id: &str, prompt: String) {
        let held = self
            .by_session
            .get_or_insert_mut(session_id.to_owned(), Held::default);
        held.newest_first.retain(|earlier| *earlier != prompt);
        held.newest_first.insert(0, prompt);
        held.newest_first.truncate(PROMPTS_HELD);
    }

    fn add_saved(&mut self, session_id: &str, saved_newest_first: &[String]) -> Held {
        let held = self
            .by_session
            .get_or_insert_mut(session_id.to_owned(), Held::default);
        for saved in saved_newest_first {
            let prompt = last_chars(saved.trim());
            if !prompt.is_empty() && !held.newest_first.contains(&prompt) {
                held.newest_first.push(prompt);
            }
        }
        held.newest_first.truncate(PROMPTS_HELD);
        held.with_saved = true;
        held.clone()
    }
}

impl RequestStore {
    pub fn hold_prompt(&mut self, req: &InterceptedRequest) {
        let prompt = req.human_prompt.trim();
        if prompt.is_empty() || req.is_tool_loop || !main_lane(req) {
            return;
        }
        self.session_prompts
            .hold(&req.session_id, last_chars(prompt));
    }

    pub async fn earlier_prompts(
        store: &Arc<RwLock<RequestStore>>,
        session_id: &str,
        limit: usize,
    ) -> Vec<String> {
        let (held, persist) = {
            let s = store.read().await;
            (s.session_prompts.of(session_id), s.persist().cloned())
        };
        if held.with_saved {
            return held.newest(limit);
        }
        let Some(saved) = saved_prompts(persist, session_id).await else {
            return held.newest(limit);
        };
        let mut s = store.write().await;
        s.session_prompts
            .add_saved(session_id, &saved)
            .newest(limit)
    }
}

async fn saved_prompts(persist: Option<PersistHandle>, session_id: &str) -> Option<Vec<String>> {
    let persist = persist?;
    let session = session_id.parse::<Uuid>().ok()?;
    match timeout(
        REQUEST_PRIME_BUDGET,
        persist.latest_prompts(session, PROMPTS_HELD),
    )
    .await
    {
        Ok(Ok(prompts)) => Some(prompts),
        Ok(Err(error)) => {
            tracing::warn!(session_id, %error, "a session's earlier prompts could not be read");
            None
        }
        Err(_) => {
            tracing::warn!(
                session_id,
                "a session's earlier prompts were not read in time"
            );
            None
        }
    }
}

fn main_lane(req: &InterceptedRequest) -> bool {
    MAIN_LANE_ORIGINS.contains(&req.turn_origin.as_str()) && req.claude_code_agent_id.is_none()
}

fn last_chars(text: &str) -> String {
    text.char_indices()
        .rev()
        .nth(CHARS_HELD - 1)
        .map_or(text, |(start, _)| &text[start..])
        .to_owned()
}

#[cfg(test)]
#[path = "session_prompts_tests.rs"]
mod tests;
