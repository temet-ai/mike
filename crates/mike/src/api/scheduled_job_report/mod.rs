#[cfg(test)]
mod db_tests;
mod part;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::{CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::response::IntoResponse;

pub(crate) use part::part;

use crate::state::AppState;
use crate::store::persistence::web_repo::WebPersist as _;

pub(crate) async fn get_run_report(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    let run = id.parse::<i64>().map_err(|_| StatusCode::BAD_REQUEST)?;
    let persist = state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let body = persist
        .web()
        .scheduled_job_run_report(run)
        .await
        .map_err(|e| {
            tracing::warn!(run, error = %e, "scheduled jobs: the run's report could not be read");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok((
        [
            (CONTENT_TYPE, "text/plain; charset=utf-8"),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    ))
}
