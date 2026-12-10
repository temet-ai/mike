use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

use super::session_rows::{
    self, ContextFacts, Counted, HeldBlock, HeldLesson, LastJudged, Place, SessionFacts,
};
use crate::session_state::Lifecycle;
use crate::session_state::actors::SessionView;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;

#[derive(Debug, Serialize)]
pub(crate) struct LifecycleFacts {
    pub lifecycle: Lifecycle,
    pub last_active_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub ended_reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Holdings {
    pub blocks: Vec<HeldBlock>,
    pub lessons: Vec<HeldLesson>,
    pub lessons_decided_in_context: i64,
    pub client_stages: Vec<String>,
    pub memos: Vec<Counted>,
}

#[derive(Debug, Serialize)]
pub(crate) struct ActorFacts {
    pub calls_24h: i64,
    pub daily_call_cap: i64,
    pub calls_by_actor_24h: Vec<Counted>,
    pub steers_24h: i64,
    pub last_judged: Vec<LastJudged>,
}

#[derive(Debug, Serialize)]
pub(crate) struct SessionStateAnswer {
    pub session: SessionFacts,
    pub place: Option<Place>,
    pub lifecycle: LifecycleFacts,
    pub context: Option<ContextFacts>,
    pub contexts: Vec<ContextFacts>,
    pub holds: Holdings,
    pub actors: ActorFacts,
}

fn parse_id(id: &str) -> (Option<i64>, Option<Uuid>) {
    match id.trim().parse::<i64>() {
        Ok(number) => (Some(number), None),
        Err(_) => (None, Uuid::parse_str(id.trim()).ok()),
    }
}

fn failed(error: impl std::fmt::Display) -> StatusCode {
    tracing::warn!(%error, "get_session_state: read failed");
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn holdings(
    pool: &PgPool,
    session: Uuid,
    context: Option<&ContextFacts>,
) -> sqlx::Result<Holdings> {
    let decided = match context {
        Some(context) => {
            session_rows::lessons_decided_in_context(pool, session, context.id).await?
        }
        None => 0,
    };
    Ok(Holdings {
        blocks: session_rows::held_blocks(pool, session).await?,
        lessons: session_rows::held_lessons(pool, session).await?,
        lessons_decided_in_context: decided,
        client_stages: session_rows::client_stages(pool, session).await?,
        memos: session_rows::memo_kinds(pool, session).await?,
    })
}

async fn actors(pool: &PgPool, view: &SessionView, cap: i64) -> sqlx::Result<ActorFacts> {
    Ok(ActorFacts {
        calls_24h: view.calls_24h,
        daily_call_cap: cap,
        calls_by_actor_24h: session_rows::calls_by_actor(pool, view.session_id).await?,
        steers_24h: session_rows::steers_24h(pool, view.session_id).await?,
        last_judged: session_rows::last_judged(pool, view.session_id).await?,
    })
}

async fn view_of(persist: &PersistHandle, session_id: i64) -> Result<SessionView, StatusCode> {
    persist
        .actor_views(&[session_id])
        .await
        .map_err(failed)?
        .into_iter()
        .next()
        .ok_or(StatusCode::NOT_FOUND)
}

pub(crate) async fn get_session_state(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<SessionStateAnswer>, StatusCode> {
    let (number, uuid) = parse_id(&id);
    if number.is_none() && uuid.is_none() {
        return Err(StatusCode::NOT_FOUND);
    }
    let persist = state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let pool = persist.pool();
    let session = session_rows::session(pool, number, uuid)
        .await
        .map_err(failed)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let view = view_of(persist, session.id).await?;
    let context = session_rows::current_context(pool, session.id)
        .await
        .map_err(failed)?;
    let cap = state.in_force.settings().session_actors_daily_call_cap;
    let answer = SessionStateAnswer {
        place: session_rows::place(pool, session.id)
            .await
            .map_err(failed)?,
        lifecycle: LifecycleFacts {
            lifecycle: view.lifecycle,
            last_active_at: view.last_active_at,
            ended_at: view.ended_at,
            ended_reason: session_rows::ended_reason(pool, session.id)
                .await
                .map_err(failed)?,
        },
        contexts: session_rows::contexts(pool, session.id)
            .await
            .map_err(failed)?,
        holds: holdings(pool, session.session_uuid, context.as_ref())
            .await
            .map_err(failed)?,
        actors: actors(pool, &view, cap).await.map_err(failed)?,
        context,
        session,
    };
    Ok(Json(answer))
}
