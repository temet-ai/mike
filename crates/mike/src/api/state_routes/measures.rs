use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::state::AppState;
use crate::store::persistence::PersistError;
use crate::store::persistence::state::actor_work::{ActorProgress, ActorWork};
use crate::store::persistence::state::milestone_measures::MilestoneMeasure;

const DEPLOY_WINDOW_DAYS: i64 = 7;

#[derive(Debug, Deserialize)]
pub(crate) struct MeasuresQuery {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub deploy: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Window {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub measures: Vec<MilestoneMeasure>,
    pub actors: Vec<ActorProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<Vec<ActorWork>>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum MeasuresAnswer {
    Window(Window),
    Deploy {
        deploy: DateTime<Utc>,
        before: Window,
        after: Window,
    },
}

async fn window(
    state: &AppState,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    with_work: bool,
) -> Result<Window, StatusCode> {
    let persist = state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let failed = |error: PersistError| {
        tracing::warn!(%error, %from, %to, "get_measures: a measure could not be read");
        StatusCode::INTERNAL_SERVER_ERROR
    };
    let measures = persist.milestone_measures(from, to).await.map_err(failed)?;
    let actors = persist
        .read_actor_progress(from, to)
        .await
        .map_err(failed)?;
    let work = match with_work {
        true => Some(persist.read_actor_work().await.map_err(failed)?),
        false => None,
    };
    Ok(Window {
        from,
        to,
        measures,
        actors,
        work,
    })
}

pub(crate) async fn get_measures(
    State(state): State<AppState>,
    Query(query): Query<MeasuresQuery>,
) -> Result<Json<MeasuresAnswer>, StatusCode> {
    if let Some(deploy) = query.deploy {
        let span = Duration::days(DEPLOY_WINDOW_DAYS);
        let before = window(&state, deploy - span, deploy, false).await?;
        let after = window(&state, deploy, deploy + span, false).await?;
        return Ok(Json(MeasuresAnswer::Deploy {
            deploy,
            before,
            after,
        }));
    }
    let to = query.to.unwrap_or_else(Utc::now);
    let from = query
        .from
        .unwrap_or(to - Duration::days(DEPLOY_WINDOW_DAYS));
    if from >= to {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(Json(MeasuresAnswer::Window(
        window(&state, from, to, query.to.is_none()).await?,
    )))
}
