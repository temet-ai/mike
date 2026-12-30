use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

use crate::api::client_serves::{by_deadline, time_left};
use crate::launch::seat_fact::{SeatRole, seat_role};
use crate::memory_keeper::deliver::{CardAsk, card_for, serves_cards};
use crate::memory_keeper::supply::Carrier;
use crate::reminders::client_context::{
    ContextBlock, KeyedBlock, declare_context_client, findings_ready_within_budget, prompt_context,
};
use crate::reminders::git_read_hint;
use crate::state::AppState;

const CARD_BUDGET: Duration = Duration::from_millis(200);
const MOST_FOR_A_CARD: Duration = Duration::from_millis(2_400);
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
    headers: HeaderMap,
    Json(request): Json<ContextRequest>,
) -> Result<Json<ContextResponse>, StatusCode> {
    let Ok(session) = Uuid::parse_str(&id) else {
        return Err(StatusCode::BAD_REQUEST);
    };
    let card_by = Instant::now() + card_budget(&headers);
    let _selector = &request.project;
    let (_, place) = crate::extract::signals::prime_request(&state, &id).await;
    let unknown_stages =
        declare_context_client(&state, &id, request.serves.iter().map(String::as_str));
    for text in &request.earlier {
        crate::held_blocks::note_sent(&id, text);
    }
    let project = session_root(&state, place);
    let (mut blocks, findings_ready) = tokio::join!(
        prompt_context(&state, session, &id, &project),
        findings_ready_within_budget(&state, &id),
    );
    if request.serves.iter().any(|s| s == "git_read_hint") {
        blocks.extend(git_read_hint::hand_over(&state, &id).await);
    }
    if request.serves.iter().any(|s| s == "memory_keeper") {
        blocks.extend(
            memory_keeper_block(
                &state,
                (session, &id),
                &request,
                place.map(|p| p.project_id),
                card_by,
            )
            .await,
        );
    }
    Ok(Json(ContextResponse {
        blocks: blocks.into_iter().map(ContextBlock::keyed).collect(),
        findings_ready,
        unknown_stages,
    }))
}

pub(crate) fn session_root(
    state: &AppState,
    place: Option<crate::store::persistence::session_tree::RequestPlace>,
) -> String {
    place
        .and_then(|place| state.persist()?.location_index().root_for(place))
        .unwrap_or_default()
}

fn card_budget(headers: &HeaderMap) -> Duration {
    time_left(headers, chrono::Utc::now().timestamp_millis())
        .map_or(CARD_BUDGET, |left| left.min(MOST_FOR_A_CARD))
}

async fn memory_keeper_block(
    state: &AppState,
    (session, id): (Uuid, &str),
    request: &ContextRequest,
    project_id: Option<i64>,
    card_by: Instant,
) -> Option<ContextBlock> {
    if !serves_cards(state) {
        return None;
    }
    if !matches!(seat_role(state, id).await, SeatRole::Plain | SeatRole::Fork) {
        return None;
    }
    let (state, prompt, cwd) = (state.clone(), request.prompt.clone(), request.cwd.clone());
    let block = by_deadline(card_by, async move {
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
