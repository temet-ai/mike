use chrono::Utc;
use uuid::Uuid;

use super::block::Block;
use super::record::spawn_record;
use super::supply::{Carrier, SupplyRequest, supply_decided};
use crate::lesson_cache::supply_hold::{self, AskedBy};
use crate::session_state::actors::{self, Decision, PEOPLE_SEATS_AND_CODEX, Policy};
use crate::state::AppState;
use crate::store::persistence::PersistHandle;

const RECENT_PROMPTS: usize = 3;

pub static POLICY: Policy = Policy::new("memory_keeper_card", PEOPLE_SEATS_AND_CODEX).uncounted();

pub fn gets_cards(persist: Option<&PersistHandle>, session: Uuid) -> bool {
    let Some(session_id) = persist.and_then(|persist| persist.id_cache.session(&session)) else {
        return true;
    };
    actors::decide_cached(persist, &POLICY, session_id) == Decision::Act
}

pub struct CardAsk<'a> {
    pub session: Uuid,
    pub project_id: Option<i64>,
    pub prompt: Option<&'a str>,
    pub cwd: Option<&'a str>,
    pub carrier: Carrier,
}

pub fn serves_cards(state: &AppState) -> bool {
    crate::state::client_serves(state, "client_serves_memory_keeper")
}

pub async fn card_for(state: &AppState, ask: &CardAsk<'_>) -> Option<Block> {
    if !gets_cards(state.persist(), ask.session) {
        return None;
    }
    let session = ask.session.to_string();
    if ask.carrier == Carrier::Tether {
        supply_hold::asked(&session, AskedBy::Context, ask.prompt.unwrap_or(""));
    }
    let recent = recent_prompts(state, &session).await;
    let snapshot = state.keeper_snapshot.load();
    let env = state.decision_env();
    let outcome = supply_decided(
        env.as_ref(),
        &snapshot,
        &SupplyRequest {
            session: ask.session,
            project_id: ask.project_id,
            prompt: ask.prompt,
            cwd: ask.cwd,
            branch: None,
            recent: recent.iter().map(String::as_str).collect(),
            carrier: ask.carrier,
            now: Utc::now(),
            supplies: supply_hold::supplies(&session),
        },
    )
    .await;
    if let Some(record) = outcome.record {
        spawn_record(state.persist().cloned(), record);
    }
    let block = outcome.block?;
    supply_hold::cards_supplied(&session, &outcome.delivered, None);
    crate::client_stages::declare_from_client(
        state,
        &session,
        [crate::client_stages::MEMORY_KEEPER],
    );
    Some(block)
}

async fn recent_prompts(state: &AppState, session_id: &str) -> Vec<String> {
    let guard = state.store.read().await;
    let ids = guard.requests_by_session_id(session_id);
    ids.iter()
        .rev()
        .filter_map(|id| guard.get(id))
        .map(|request| request.human_prompt.clone())
        .filter(|prompt| !prompt.trim().is_empty())
        .take(RECENT_PROMPTS)
        .collect()
}

#[cfg(test)]
#[path = "deliver_tests.rs"]
mod deliver_tests;
