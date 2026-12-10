use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::state::AppState;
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
) -> Result<Window, StatusCode> {
    let persist = state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let measures = persist
        .milestone_measures(from, to)
        .await
        .map_err(|error| {
            tracing::warn!(%error, %from, %to, "get_measures: milestone_measures failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(Window { from, to, measures })
}

pub(crate) async fn get_measures(
    State(state): State<AppState>,
    Query(query): Query<MeasuresQuery>,
) -> Result<Json<MeasuresAnswer>, StatusCode> {
    if let Some(deploy) = query.deploy {
        let span = Duration::days(DEPLOY_WINDOW_DAYS);
        let before = window(&state, deploy - span, deploy).await?;
        let after = window(&state, deploy, deploy + span).await?;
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
        window(&state, from, to).await?,
    )))
}
