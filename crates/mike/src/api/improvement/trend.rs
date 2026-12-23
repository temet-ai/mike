use crate::store::persistence::eval_repo::EvalPersist as _;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::state::AppState;
use crate::store::persistence::improvement::trend::WeeklyShare;

fn error(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn unavailable() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "session persistence is disabled".to_owned(),
    )
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct TrendQuery {
    pub weeks: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct TrendPointView {
    pub week_end: DateTime<Utc>,
    pub k: i64,
    pub n: i64,
    pub judges: serde_json::Value,
    pub lessons_approved: i64,
}

impl From<WeeklyShare> for TrendPointView {
    fn from(p: WeeklyShare) -> Self {
        TrendPointView {
            week_end: p.week_end,
            k: p.k,
            n: p.n,
            judges: p.judges,
            lessons_approved: p.lessons_approved,
        }
    }
}

pub(crate) async fn get_trend(
    State(state): State<AppState>,
    Query(q): Query<TrendQuery>,
) -> Response {
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    let weeks = q.weeks.unwrap_or(8).clamp(1, 52);
    match persist
        .eval()
        .list_weekly_corrected_share(Utc::now(), weeks)
        .await
    {
        Ok(rows) => {
            let points: Vec<TrendPointView> = rows.into_iter().map(TrendPointView::from).collect();
            Json(json!({ "points": points })).into_response()
        }
        Err(e) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("persistence error: {e}"),
        ),
    }
}
