use axum::Json;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use chrono::Utc;

use crate::base_state::BaseState;
use crate::finish_checks::report::{self, FinishChecksQuery};
use crate::web_base::errors::{persist_error_response, persist_unavailable_response};

pub async fn get_finish_checks(
    State(state): State<BaseState>,
    Query(query): Query<FinishChecksQuery>,
) -> Response {
    let Some(persist) = state.persist() else {
        return persist_unavailable_response();
    };
    match report::load(persist, query, Utc::now()).await {
        Ok(checks) => Json(checks).into_response(),
        Err(e) => persist_error_response(e),
    }
}
