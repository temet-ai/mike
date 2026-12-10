use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::time::Instant;
use uuid::Uuid;

use crate::api::client_serves::by_deadline;
use crate::client_takes::TakeKey;
use crate::session_state::contexts::ContextCause;
use crate::state::AppState;
use crate::store::persistence::session_state::client_report::ClientProject;

const HOLDS_BUDGET: Duration = Duration::from_millis(300);

#[derive(Debug, Serialize)]
pub(crate) struct ContextNow {
    id: i64,
    began_at: DateTime<Utc>,
    cause: ContextCause,
}

#[derive(Debug, Serialize)]
pub(crate) struct ClientState {
    project: Option<ClientProject>,
    context: Option<ContextNow>,
    holds: Option<Vec<TakeKey>>,
}

pub(crate) async fn get_client_state(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ClientState>, StatusCode> {
    let Ok(session) = Uuid::parse_str(&id) else {
        return Err(StatusCode::BAD_REQUEST);
    };
    let Some(persist) = state.persist().cloned() else {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    };
    let (project, context) = tokio::join!(
        persist.client_project(session),
        persist.current_context_of(session)
    );
    let project = project.map_err(|error| failed(session, &error))?;
    let context = context.map_err(|error| failed(session, &error))?;
    Ok(Json(ClientState {
        project,
        context: context.map(|row| ContextNow {
            id: row.id,
            began_at: row.began_at,
            cause: row.cause,
        }),
        holds: holds(&state, &id).await,
    }))
}

fn failed(session: Uuid, error: &impl std::fmt::Display) -> StatusCode {
    tracing::warn!(session_id = %session, %error, "client state: read failed");
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn holds(state: &AppState, id: &str) -> Option<Vec<TakeKey>> {
    if !crate::held_blocks::knows(id)
        && let Some(persist) = state.persist().cloned()
    {
        let session = id.to_owned();
        let loaded = by_deadline(Instant::now() + HOLDS_BUDGET, async move {
            persist.load_held_blocks(&session).await
        })
        .await;
        if let Some(Err(error)) = loaded {
            tracing::warn!(session_id = %id, %error, "client state: loading held blocks failed");
        }
    }
    crate::held_blocks::client_holds(id).map(|keys| keys.iter().map(TakeKey::from).collect())
}
