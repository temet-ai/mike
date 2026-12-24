use crate::store::persistence::eval_repo::EvalPersist as _;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::json;

use crate::state::AppState;
use crate::store::persistence::improvement::summary::ImprovementSummary;

fn error(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn unavailable() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "session persistence is disabled".to_owned(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct SummaryView {
    pub lessons_approved_7d: i64,
    pub lessons_rejected_7d: i64,
}

impl From<ImprovementSummary> for SummaryView {
    fn from(s: ImprovementSummary) -> Self {
        SummaryView {
            lessons_approved_7d: s.lessons_approved_7d,
            lessons_rejected_7d: s.lessons_rejected_7d,
        }
    }
}

pub(crate) async fn get_counts(State(state): State<AppState>) -> Response {
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    match persist.eval().improvement_counts().await {
        Ok(summary) => Json(SummaryView::from(summary)).into_response(),
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("persistence error: {e}"),
        ),
    }
}
