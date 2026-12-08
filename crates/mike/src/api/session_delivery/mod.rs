use crate::store::persistence::web_repo::WebPersist as _;
mod assemble;
pub(crate) mod dto;
mod profile;

#[cfg(test)]
mod db_tests;
#[cfg(test)]
mod tests;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use uuid::Uuid;

use crate::state::AppState;
use dto::SessionDeliveryDto;
use profile::{DELIVERY_TOGGLES, ProfileInputs};

const RECALL_TOOLS: [&str; 4] = [
    "mcp__mike__recall_project_context",
    "mcp__mike__recall_similar_turns",
    "mcp__mike__search_project_knowledge",
    "mcp__mike__read_project_knowledge",
];

pub(crate) async fn get_session_delivery(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SessionDeliveryDto>, StatusCode> {
    let Ok(session) = Uuid::parse_str(&id) else {
        return Err(StatusCode::NOT_FOUND);
    };
    let Some(handle) = state.persist() else {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    };
    let toggle_keys: Vec<String> = DELIVERY_TOGGLES
        .iter()
        .map(|key| (*key).to_owned())
        .collect();
    let recall_tools: Vec<String> = RECALL_TOOLS.iter().map(|tool| (*tool).to_owned()).collect();
    let rows = handle
        .web().session_delivery(session, &toggle_keys, &recall_tools)
        .await
        .map_err(|error| {
            tracing::warn!(session_id = %session, error = %error, "get_session_delivery: DB query failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .ok_or(StatusCode::NOT_FOUND)?;

    let current_toggles = state.in_force.toggles();
    let current_settings = state.in_force.settings();
    let found =
        crate::state::toggle_freeze::frozen_for_delivery(&state, &session.to_string()).await;
    let freeze = crate::state::toggle_freeze::report(found.as_ref(), state.in_force.version());
    let frozen = found.map(|held| held.toggles);
    let inputs = ProfileInputs {
        current_toggles: &current_toggles,
        current_settings: &current_settings,
        frozen: frozen.as_deref(),
        freeze,
    };
    Ok(Json(assemble::assemble(&rows, &inputs, chrono::Utc::now())))
}
