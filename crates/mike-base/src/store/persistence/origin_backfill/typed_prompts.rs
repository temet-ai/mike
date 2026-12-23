use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use serde_json::Value as JsonValue;

use super::super::capture_classification::classify_author_kind;
use super::super::turn_lifecycle::opened_by_code;
use super::super::{PersistError, PersistHandle};
use crate::extract::request::{
    TurnType, extract_subagent_persona, extract_system_prompt, extract_turn_origin,
};
use crate::wire::genuine::disposition::{LaneFacts, turn_disposition};
use crate::wire::genuine::markers::{INTERRUPTED_BY_USER, MID_TURN_LEAD_IN};
use crate::wire::genuine::{PromptInput, SessionPromptFacts, classify_prompt};

const STORED_AS_AGENTS: &str = "subagent";
const CLAUDE_CODE_SUBAGENT_MARK: &str = "cc_is_subagent=true";
const BODIES_AT_ONCE: usize = 25;

pub type Window = (DateTime<Utc>, DateTime<Utc>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypedPrompt {
    pub request_id: i64,
    pub session_id: i64,
    pub created_at: DateTime<Utc>,
    pub turn_type: String,
    pub new_origin: Option<String>,
    pub new_author: Option<&'static str>,
    pub opened_by: Option<&'static str>,
}

#[derive(Debug, Default)]
pub struct MislabelledPage {
    pub read: u64,
    pub without_body: u64,
    pub prompts: Vec<TypedPrompt>,
    pub last: Option<(DateTime<Utc>, i64)>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct StoredRequest {
    pub request_id: i64,
    pub session_id: i64,
    pub created_at: DateTime<Utc>,
    pub is_tool_loop: bool,
    pub human_prompt: String,
    pub last_user_message: String,
    pub turn_type: String,
    pub user_agent: Option<String>,
    pub envelope: Option<Vec<u8>>,
    pub messages_apart: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct LoopPrompt {
    request_id: i64,
    session_id: i64,
    created_at: DateTime<Utc>,
    human_prompt: String,
    last_user_message: String,
    user_agent: Option<String>,
}

fn turn_type_of(code: &str) -> TurnType {
    match code {
        "tool_loop" => TurnType::ToolLoop,
        "continuation" => TurnType::Continuation,
        _ => TurnType::UserPrompt,
    }
}

fn persona_in(envelope: &[u8]) -> Option<String> {
    let body: JsonValue = serde_json::from_slice(envelope).ok()?;
    extract_subagent_persona(&extract_system_prompt(&body)?)
}

pub fn origin_today(
    body: &JsonValue,
    turn_type: &str,
    session_persona: Option<&str>,
) -> Option<String> {
    let system_prompt = extract_system_prompt(body)?;
    if system_prompt.contains(CLAUDE_CODE_SUBAGENT_MARK) {
        return None;
    }
    let origin = extract_turn_origin(
        body,
        Some(&system_prompt),
        None,
        &turn_type_of(turn_type),
        true,
        session_persona,
    )
    .to_string();
    (origin != STORED_AS_AGENTS).then_some(origin)
}

struct PromptFacts<'a> {
    origin: &'a str,
    turn_type: &'a str,
    author: &'a str,
    human_prompt: &'a str,
    last_user_message: &'a str,
    user_agent: Option<&'a str>,
}

fn opener_of(prompt: &PromptFacts<'_>) -> Option<&'static str> {
    let class = classify_prompt(&PromptInput {
        text: prompt.human_prompt,
        last_user_message: Some(prompt.last_user_message),
        author: prompt.author,
        has_agent_id: false,
        session: SessionPromptFacts::of(prompt.user_agent, None),
    });
    let disposition = turn_disposition(
        &LaneFacts {
            turn_origin: prompt.origin,
            is_user_prompt_type: prompt.turn_type == "user_prompt",
            has_agent_id: false,
        },
        &class,
    );
    opened_by_code(disposition)
}

pub fn relabelled(stored: &StoredRequest, new_origin: String) -> TypedPrompt {
    let author = classify_author_kind(
        &new_origin,
        &stored.human_prompt,
        &stored.last_user_message,
        stored.is_tool_loop,
        false,
    );
    let opened_by = opener_of(&PromptFacts {
        origin: &new_origin,
        turn_type: &stored.turn_type,
        author,
        human_prompt: &stored.human_prompt,
        last_user_message: &stored.last_user_message,
        user_agent: stored.user_agent.as_deref(),
    });
    TypedPrompt {
        request_id: stored.request_id,
        session_id: stored.session_id,
        created_at: stored.created_at,
        turn_type: stored.turn_type.clone(),
        new_origin: Some(new_origin),
        new_author: Some(author),
        opened_by,
    }
}

fn typed_in_loop(stored: LoopPrompt) -> Option<TypedPrompt> {
    let class = classify_prompt(&PromptInput {
        text: &stored.human_prompt,
        last_user_message: Some(&stored.last_user_message),
        author: "operator",
        has_agent_id: false,
        session: SessionPromptFacts::of(stored.user_agent.as_deref(), None),
    });
    let disposition = turn_disposition(
        &LaneFacts {
            turn_origin: "primary",
            is_user_prompt_type: false,
            has_agent_id: false,
        },
        &class,
    );
    let opened_by = opened_by_code(disposition.opens_from_loop()?)?;
    Some(TypedPrompt {
        request_id: stored.request_id,
        session_id: stored.session_id,
        created_at: stored.created_at,
        turn_type: "tool_loop".to_string(),
        new_origin: None,
        new_author: None,
        opened_by: Some(opened_by),
    })
}

pub fn by_session(prompts: Vec<TypedPrompt>) -> Vec<Vec<TypedPrompt>> {
    let mut sessions: BTreeMap<i64, Vec<TypedPrompt>> = BTreeMap::new();
    for prompt in prompts {
        sessions.entry(prompt.session_id).or_default().push(prompt);
    }
    sessions.into_values().collect()
}

impl PersistHandle {
    pub async fn mislabelled_prompts_page(
        &self,
        window: Window,
        after: (DateTime<Utc>, i64),
        limit: i64,
    ) -> Result<MislabelledPage, PersistError> {
        let rows = sqlx::query_file_as!(
            StoredRequest,
            "src/store/persistence/origin_backfill/mislabelled.sql",
            window.0,
            window.1,
            after.0,
            after.1,
            limit,
        )
        .fetch_all(self.pool())
        .await?;
        let sessions: HashSet<i64> = rows.iter().map(|row| row.session_id).collect();
        let personas = self.session_personas(&Vec::from_iter(sessions)).await?;
        let mut page = MislabelledPage {
            read: rows.len() as u64,
            last: rows.last().map(|row| (row.created_at, row.request_id)),
            ..MislabelledPage::default()
        };
        for chunk in rows.chunks(BODIES_AT_ONCE) {
            self.relabel_chunk(chunk, &personas, &mut page).await?;
        }
        Ok(page)
    }

    async fn relabel_chunk(
        &self,
        rows: &[StoredRequest],
        personas: &HashMap<i64, String>,
        page: &mut MislabelledPage,
    ) -> Result<(), PersistError> {
        let mut main_lane = Vec::new();
        for row in rows {
            let Some(body) = row.envelope.as_deref().and_then(parse_body) else {
                page.without_body += 1;
                continue;
            };
            let persona = personas.get(&row.session_id).map(String::as_str);
            if origin_today(&body, &row.turn_type, persona).is_some() {
                main_lane.push((row, body));
            }
        }
        let rebuilt = self.rebuilt_bodies(&main_lane).await?;
        for (row, body) in main_lane {
            let persona = personas.get(&row.session_id).map(String::as_str);
            let body = rebuilt.get(&row.request_id).unwrap_or(&body);
            if let Some(origin) = origin_today(body, &row.turn_type, persona) {
                page.prompts.push(relabelled(row, origin));
            }
        }
        Ok(())
    }

    async fn rebuilt_bodies(
        &self,
        rows: &[(&StoredRequest, JsonValue)],
    ) -> Result<HashMap<i64, JsonValue>, PersistError> {
        let ids: Vec<i64> = rows
            .iter()
            .filter(|(row, _)| row.messages_apart)
            .map(|(row, _)| row.request_id)
            .collect();
        let bodies = self.fetch_request_bodies_batch(&ids).await?;
        Ok(bodies
            .into_iter()
            .filter_map(|(id, bytes)| parse_body(&bytes).map(|body| (id, body)))
            .collect())
    }

    async fn session_personas(
        &self,
        session_ids: &[i64],
    ) -> Result<HashMap<i64, String>, PersistError> {
        let rows = sqlx::query_file!(
            "src/store/persistence/origin_backfill/first_main_envelopes.sql",
            session_ids,
        )
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| Some((row.session_id, persona_in(&row.envelope)?)))
            .collect())
    }

    pub async fn prompts_typed_in_loops(
        &self,
        window: Window,
    ) -> Result<Vec<TypedPrompt>, PersistError> {
        let mut prompts = Vec::new();
        for (from, until) in days_of(window) {
            let rows = sqlx::query_file_as!(
                LoopPrompt,
                "src/store/persistence/origin_backfill/typed_in_loops.sql",
                from,
                until,
                INTERRUPTED_BY_USER,
                MID_TURN_LEAD_IN,
            )
            .fetch_all(self.pool())
            .await?;
            prompts.extend(rows.into_iter().filter_map(typed_in_loop));
        }
        Ok(prompts)
    }
}

fn days_of((from, until): Window) -> impl Iterator<Item = Window> {
    std::iter::successors(Some(from), |day| Some(*day + Duration::days(1)))
        .take_while(move |day| *day < until)
        .map(move |day| (day, until.min(day + Duration::days(1))))
}

fn parse_body(bytes: &[u8]) -> Option<JsonValue> {
    serde_json::from_slice(bytes).ok()
}

#[cfg(test)]
#[path = "typed_prompts_tests.rs"]
mod tests;
