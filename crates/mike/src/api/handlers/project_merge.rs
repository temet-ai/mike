use super::*;
use crate::store::persistence::project_merge::ProjectMergeError;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};
use uuid::Uuid;

use crate::api::eval::labels::spa_origin;
use crate::project_pairs::decided::{
    API, PairFacts, SAME_REPOSITORY, WEB_APP, learn_in_background,
};

pub(crate) fn came_through(headers: &HeaderMap, state: &AppState) -> &'static str {
    if spa_origin(headers, state).is_some() {
        WEB_APP
    } else {
        API
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct ProjectMergeRequest {
    pub(crate) into_project_uuid: Uuid,
}

pub(crate) async fn post_project_merge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_path): Path<String>,
    Json(body): Json<ProjectMergeRequest>,
) -> Response {
    let Some(persist) = state.persist.as_ref() else {
        return persist_unavailable_response();
    };
    let pair = PairFacts::read(persist, &project_path, body.into_project_uuid).await;
    match persist
        .web()
        .merge_project_into(&project_path, body.into_project_uuid)
        .await
    {
        Ok(merged) => {
            keep_decision(&state, persist, pair, came_through(&headers, &state)).await;
            Json(merged).into_response()
        }
        Err(ProjectMergeError::UnknownSource) => {
            (StatusCode::NOT_FOUND, "unknown project").into_response()
        }
        Err(ProjectMergeError::UnknownTarget) => {
            (StatusCode::NOT_FOUND, "unknown target project").into_response()
        }
        Err(ProjectMergeError::SameProject) => (
            StatusCode::BAD_REQUEST,
            "a project cannot be made part of itself",
        )
            .into_response(),
        Err(ProjectMergeError::Db(e)) => persist_error_response(e),
    }
}

async fn keep_decision(
    state: &AppState,
    persist: &PersistHandle,
    pair: Result<Option<PairFacts>, PersistError>,
    came_through: &str,
) {
    let kept = match pair {
        Ok(Some(pair)) => pair.keep(persist, SAME_REPOSITORY, came_through).await,
        Ok(None) => Ok(()),
        Err(error) => Err(error),
    };
    match kept {
        Ok(()) => learn_in_background(state, persist),
        Err(error) => {
            tracing::warn!(%error, "project_merge: the merge is done, but the decision behind it could not be kept");
        }
    }
}
