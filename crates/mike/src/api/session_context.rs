use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

use crate::api::client_serves::by_deadline;
use crate::launch::seat_fact::{SeatRole, seat_role};
use crate::memory_keeper::deliver::{CardAsk, card_for, serves_cards};
use crate::memory_keeper::supply::Carrier;
use crate::reminders::client_context::{
    ContextBlock, KeyedBlock, declare_context_client, findings_ready_within_budget, prompt_context,
};
use crate::reminders::git_read_hint;
use crate::state::AppState;

const CARD_BUDGET: Duration = Duration::from_millis(200);
const PLACE_BUDGET: Duration = Duration::from_millis(50);
pub(crate) const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Deserialize)]
pub(crate) struct ContextRequest {
    project: String,
    #[serde(default)]
    serves: Vec<String>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    earlier: Vec<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ContextResponse {
    blocks: Vec<KeyedBlock>,
    findings_ready: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    unknown_stages: Vec<String>,
}

pub(crate) async fn post_session_context(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<ContextRequest>,
) -> Result<Json<ContextResponse>, StatusCode> {
    let Ok(session) = Uuid::parse_str(&id) else {
        return Err(StatusCode::BAD_REQUEST);
    };
    crate::state_store::prime_session(&id, crate::state_store::REQUEST_PRIME_BUDGET).await;
    let unknown_stages =
        declare_context_client(&state, &id, request.serves.iter().map(String::as_str));
    for text in &request.earlier {
        crate::held_blocks::note_sent(&id, text);
    }
    let project = session_root(&state, session, &request.project).await;
    let (mut blocks, findings_ready) = tokio::join!(
        prompt_context(&state, session, &id, &project),
        findings_ready_within_budget(&state, &id),
    );
    if request.serves.iter().any(|s| s == "git_read_hint") {
        blocks.extend(git_read_hint::hand_over(&state, &id).await);
    }
    if request.serves.iter().any(|s| s == "memory_keeper") {
        blocks.extend(memory_keeper_block(&state, session, &id, &request).await);
    }
    Ok(Json(ContextResponse {
        blocks: blocks.into_iter().map(ContextBlock::keyed).collect(),
        findings_ready,
        unknown_stages,
    }))
}

pub(crate) async fn session_root(state: &AppState, session: Uuid, body_project: &str) -> String {
    session_root_within(state, session, body_project, PLACE_BUDGET).await
}

pub(crate) async fn session_root_within(
    state: &AppState,
    session: Uuid,
    body_project: &str,
    budget: Duration,
) -> String {
    let Some(persist) = state.persist().cloned() else {
        return body_project.to_owned();
    };
    let place = by_deadline(Instant::now() + budget, async move {
        persist
            .session_place(crate::store::persistence::session_tree::SessionRef::Uuid(
                session,
            ))
            .await
    })
    .await;
    match place {
        Some(Ok(Some(place))) => place.root_path.unwrap_or_else(|| body_project.to_owned()),
        Some(Ok(None)) | None => body_project.to_owned(),
        Some(Err(error)) => {
            tracing::warn!(session_id = %session, %error, "/context: reading the session's place failed");
            body_project.to_owned()
        }
    }
}

async fn request_project_id(state: &AppState, session: &str, project: &str) -> Option<i64> {
    if let Some(project_id) = state.session_places.get(session) {
        return Some(project_id);
    }
    let persist = state.persist()?;
    let selector = project.trim();
    if selector.is_empty() {
        return None;
    }
    persist
        .select_project_id(selector, persist.host_machine())
        .await
        .ok()
}

async fn memory_keeper_block(
    state: &AppState,
    session: Uuid,
    id: &str,
    request: &ContextRequest,
) -> Option<ContextBlock> {
    if !serves_cards(state) {
        return None;
    }
    if !matches!(seat_role(state, id).await, SeatRole::Plain | SeatRole::Fork) {
        return None;
    }
    let project_id = request_project_id(state, id, &request.project).await;
    let (state, prompt, cwd) = (state.clone(), request.prompt.clone(), request.cwd.clone());
    let block = by_deadline(Instant::now() + CARD_BUDGET, async move {
        card_for(
            &state,
            &CardAsk {
                session,
                project_id,
                prompt: prompt.as_deref(),
                cwd: cwd.as_deref(),
                carrier: Carrier::Tether,
            },
        )
        .await
    })
    .await
    .flatten()?;
    Some(ContextBlock {
        stage: "memory_keeper",
        text: block.text,
    })
}

#[cfg(test)]
mod tests;
