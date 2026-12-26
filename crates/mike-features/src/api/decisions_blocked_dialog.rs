use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::launch::herdr::prompt::blocked_jev::{Named, POINT, named_key};
use crate::launch::herdr::prompt::blocked_remote::{BlockedDialogAnswer, BlockedDialogRequest};
use crate::launch::herdr::prompt::blocked_shown::{Shown, confirm};
use crate::state::AppState;

type Refusal = (StatusCode, Json<Value>);

fn refuse(status: StatusCode, error: impl Into<String>) -> Refusal {
    (status, Json(json!({ "error": error.into() })))
}

fn answer(named: Option<Named>, applies: bool) -> BlockedDialogAnswer {
    BlockedDialogAnswer {
        dialog: named.map(|one| one.key.to_owned()),
        layer: if applies { "on" } else { "off" }.to_owned(),
        attempt_id: named.and_then(|one| one.attempt_id),
    }
}

fn context_of(request: &BlockedDialogRequest) -> Value {
    match request.session.as_deref() {
        Some(session) => json!({"session": session}),
        None => json!({}),
    }
}

pub async fn post_blocked_dialog(
    State(state): State<AppState>,
    Json(request): Json<BlockedDialogRequest>,
) -> Json<BlockedDialogAnswer> {
    let Some(decider) = state.decider(POINT) else {
        return Json(answer(None, false));
    };
    let applies = decider.applies();
    let named = named_key(&decider, &request.screen, context_of(&request)).await;
    Json(answer(named, applies))
}

pub async fn post_blocked_dialog_shown(
    State(state): State<AppState>,
    Json(shown): Json<Shown>,
) -> Result<Json<Value>, Refusal> {
    if !shown.is_well_formed() {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "status_digest must be the SHA-256 of the status that was shown",
        ));
    }
    let Some(persist) = state.persist() else {
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "persistence is disabled; nothing was recorded",
        ));
    };
    let confirmed = confirm(persist, &shown)
        .await
        .map_err(|error| refuse(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    Ok(Json(json!({ "confirmed": confirmed })))
}

#[cfg(test)]
#[path = "decisions_blocked_dialog_tests.rs"]
mod tests;
