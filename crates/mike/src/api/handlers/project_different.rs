use super::*;
use crate::project_pairs::decided::{DIFFERENT, PairFacts, learn_in_background};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub(crate) struct DifferentRequest {
    pub(crate) other_project_uuid: Uuid,
}

#[derive(Debug, Serialize)]
pub(crate) struct DifferentAnswer {
    pub(crate) decision: &'static str,
}

pub(crate) async fn post_project_different(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_path): Path<String>,
    Json(body): Json<DifferentRequest>,
) -> Response {
    let Some(persist) = state.persist.as_ref() else {
        return persist_unavailable_response();
    };
    let pair = match PairFacts::read(persist, &project_path, body.other_project_uuid).await {
        Ok(Some(pair)) => pair,
        Ok(None) => return (StatusCode::NOT_FOUND, "unknown project").into_response(),
        Err(error) => return persist_error_response(error),
    };
    if pair.is_one_project() {
        let refusal = "a project cannot be different from itself";
        return (StatusCode::BAD_REQUEST, refusal).into_response();
    }
    let through = came_through(&headers, &state);
    if let Err(error) = pair.keep(persist, DIFFERENT, through).await {
        return persist_error_response(error);
    }
    learn_in_background(&state, persist);
    Json(DifferentAnswer {
        decision: DIFFERENT,
    })
    .into_response()
}
