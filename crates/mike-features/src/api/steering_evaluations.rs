use crate::store::persistence::steerer_repo::SteererPersist as _;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::api::labels_kept::labels_are_kept;
use crate::state::AppState;
use crate::store::persistence::steering_evaluations::{EvaluationFilter, EvaluationListRow};

const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;

#[derive(Debug, Deserialize)]
pub struct EvaluationListQuery {
    pub steerer_id: Option<i64>,
    pub mode: Option<String>,
    pub status: Option<String>,
    pub limit: Option<i64>,
    pub before_id: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct EvaluationPage {
    pub session_uuid: uuid::Uuid,
    pub total_count: i64,
    pub evaluations: Vec<EvaluationListRow>,
    pub next_before_id: Option<i64>,
}

fn error(status: StatusCode, message: String) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

fn unavailable() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "session persistence is disabled; evaluations are not available".to_owned(),
    )
}

pub async fn list_session_evaluations(
    State(state): State<AppState>,
    Path(session_uuid): Path<uuid::Uuid>,
    Query(query): Query<EvaluationListQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return error(
            StatusCode::BAD_REQUEST,
            format!("limit must be between 1 and {MAX_LIMIT}, got {limit}"),
        );
    }
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    let filter = EvaluationFilter {
        session_uuid,
        steerer_id: query.steerer_id,
        mode: query.mode,
        status: query.status,
        before_id: query.before_id,
        limit: limit + 1,
    };
    let (mut rows, total_count) = match persist.steerer().list_session_evaluations(&filter).await {
        Ok(page) => page,
        Err(e) => return persistence_error(&e),
    };
    let total_count = if rows.is_empty() && query.before_id.is_some() {
        persist
            .steerer()
            .count_session_evaluations(&filter)
            .await
            .unwrap_or(total_count)
    } else {
        total_count
    };
    let has_more = rows.len() > usize::try_from(limit).unwrap_or(0);
    rows.truncate(usize::try_from(limit).unwrap_or(0));
    let next_before_id = if has_more {
        rows.last().map(|r| r.id)
    } else {
        None
    };
    Json(EvaluationPage {
        session_uuid,
        total_count,
        evaluations: rows,
        next_before_id,
    })
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct LabelBody {
    pub label: String,
    pub note: Option<String>,
}

fn persistence_error(e: &crate::store::persistence::PersistError) -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("persistence error: {e}"),
    )
}

pub async fn label_evaluation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(uuid): Path<uuid::Uuid>,
    Json(body): Json<LabelBody>,
) -> Response {
    if !matches!(body.label.as_str(), "right" | "wrong") {
        return error(
            StatusCode::BAD_REQUEST,
            format!("label {:?} is not right or wrong", body.label),
        );
    }
    if crate::api::eval::labels::spa_origin(&headers, &state).is_none() {
        return error(
            StatusCode::FORBIDDEN,
            "the operator's verdict on a fire is written from the SPA only (D2)".to_owned(),
        );
    }
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    if let Err(why) = labels_are_kept(persist) {
        return error(StatusCode::SERVICE_UNAVAILABLE, why.to_owned());
    }
    let holdout = match crate::eval::labels::holdout_percent(persist).await {
        Ok(h) => h,
        Err(e) => return persistence_error(&e),
    };
    match persist
        .steerer()
        .label_steer_evaluation(uuid, &body.label, body.note.as_deref(), holdout)
        .await
    {
        Ok(Some(id)) => Json(serde_json::json!({ "label_id": id })).into_response(),
        Ok(None) => error(StatusCode::NOT_FOUND, format!("no evaluation {uuid}")),
        Err(e) => persistence_error(&e),
    }
}
