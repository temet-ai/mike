use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::client_takes::{self, DropReason, TakeKey};
use crate::session_state::contexts::{ClientCause, ClientEvent};
use crate::session_state::current;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::session_state::client_report::{ClientStart, StartSource};
use crate::store::persistence::session_state::turn_ends::TurnEnd;

#[derive(Debug, Deserialize)]
pub(crate) struct ClientReport {
    #[serde(default)]
    events: Vec<ReportEvent>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ReportEvent {
    event_id: Uuid,
    at_ms: i64,
    #[serde(flatten)]
    kind: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum EventKind {
    Started {
        source: StartSource,
        #[serde(default)]
        continues: Option<Uuid>,
        #[serde(default)]
        permission_mode: Option<String>,
    },
    PermissionMode {
        mode: String,
    },
    Compacted,
    Cleared,
    TakeKept {
        take_id: String,
        keys: Vec<TakeKey>,
    },
    TakeCut {
        take_id: String,
        keys: Vec<TakeKey>,
    },
    TakeDropped {
        take_id: String,
        reason: DropReason,
    },
    TurnEnded {
        #[serde(default)]
        end: Option<String>,
        #[serde(default)]
        duration_ms: Option<i64>,
    },
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Failed {
    event_id: Uuid,
    error: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct ReportAnswer {
    accepted: Vec<Uuid>,
    failed: Vec<Failed>,
}

pub(crate) async fn post_client_report(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(report): Json<ClientReport>,
) -> Result<Json<ReportAnswer>, StatusCode> {
    let Ok(session) = Uuid::parse_str(&id) else {
        return Err(StatusCode::BAD_REQUEST);
    };
    let mut answer = ReportAnswer {
        accepted: Vec::new(),
        failed: Vec::new(),
    };
    for event in report.events {
        match apply(&state, session, &id, &event).await {
            Ok(()) => answer.accepted.push(event.event_id),
            Err(error) => {
                tracing::warn!(session_id = %session, event_id = %event.event_id, %error, "client report: event not recorded");
                answer.failed.push(Failed {
                    event_id: event.event_id,
                    error,
                });
            }
        }
    }
    Ok(Json(answer))
}

fn at_of(at_ms: i64) -> Result<DateTime<Utc>, String> {
    Utc.timestamp_millis_opt(at_ms)
        .single()
        .ok_or_else(|| format!("at_ms {at_ms} is not a time"))
}

fn persist(state: &AppState) -> Result<&PersistHandle, String> {
    state.persist().ok_or_else(|| "no database".to_owned())
}

async fn apply(
    state: &AppState,
    session: Uuid,
    id: &str,
    event: &ReportEvent,
) -> Result<(), String> {
    let at = at_of(event.at_ms)?;
    let kind = EventKind::deserialize(&event.kind).map_err(|error| error.to_string())?;
    match &kind {
        EventKind::Started {
            source,
            continues,
            permission_mode,
        } => {
            let start = ClientStart {
                source: *source,
                continues: *continues,
                permission_mode: permission_mode
                    .clone()
                    .filter(|mode| !mode.trim().is_empty()),
            };
            persist(state)?
                .record_client_start(session, &start)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
        EventKind::PermissionMode { mode } => {
            let start = ClientStart {
                source: StartSource::Startup,
                continues: None,
                permission_mode: Some(mode.clone()).filter(|mode| !mode.trim().is_empty()),
            };
            persist(state)?
                .record_client_start(session, &start)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
        EventKind::Compacted => {
            context(
                state,
                session,
                id,
                ClientCause::Compacted,
                event.event_id,
                at,
            )
            .await
        }
        EventKind::Cleared => {
            context(state, session, id, ClientCause::Cleared, event.event_id, at).await
        }
        EventKind::TakeKept { take_id, keys } => {
            client_takes::keep(id, take_id, at, keys.clone());
            Ok(())
        }
        EventKind::TakeCut { take_id, keys } => {
            client_takes::cut(id, take_id, keys.clone(), at);
            Ok(())
        }
        EventKind::TakeDropped { take_id, reason } => {
            client_takes::drop_take(id, take_id, *reason, at);
            Ok(())
        }
        EventKind::TurnEnded { end, duration_ms } => persist(state)?
            .record_turn_end(
                session,
                TurnEnd {
                    at,
                    outcome: end.clone(),
                    duration_ms: *duration_ms,
                },
            )
            .await
            .map_err(|error| error.to_string()),
    }
}

async fn context(
    state: &AppState,
    session: Uuid,
    id: &str,
    cause: ClientCause,
    event_id: Uuid,
    at: DateTime<Utc>,
) -> Result<(), String> {
    let row = persist(state)?
        .record_client_context(session, cause, ClientEvent { event_id, at })
        .await
        .map_err(|error| error.to_string())?;
    if let Some(row) = row {
        current::remember(id, row);
    }
    crate::held_blocks::note_context_reset(id);
    Ok(())
}
