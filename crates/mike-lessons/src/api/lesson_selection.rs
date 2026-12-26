use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::eval::labels::spa_origin;
use crate::decision_labels::LabelSettings;
use crate::lesson_use::standing::Retired;
use crate::lesson_worker::relevance::reload_selection;
use crate::parts::PartSettings as _;
use crate::state::AppState;
use crate::store::persistence::lessons::selection::{KeptFit, TakenBackBy};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{ActiveDbTarget, PersistError, PersistHandle};

const FITS: i64 = 20;
const MOST_FITS: i64 = 200;
const FROM_THE_PAGE_ONLY: &str = "a lesson model is taken out of use from the mike web app only";
const NOT_KEPT_HERE: &str = "mike runs on its local fallback database, because the shared one could not be reached when it started. A change made there is not copied back, so the model would be in use again. Nothing was changed. Do it again when mike has been restarted with the shared database in reach.";

#[derive(Debug, Deserialize)]
pub struct Asked {
    limit: Option<i64>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SelectionFits {
    pub switched_on: bool,
    pub in_force: Option<i64>,
    pub used_here: Option<i64>,
    pub fits: Vec<KeptFit>,
}

#[derive(Debug, Deserialize)]
pub struct TakeBack {
    why: String,
}

fn persist(state: &AppState) -> Result<&PersistHandle, StatusCode> {
    state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)
}

fn failed(error: PersistError) -> StatusCode {
    tracing::warn!(%error, "lesson selection fits not read or changed");
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn fits(state: &AppState, limit: i64) -> Result<Json<SelectionFits>, StatusCode> {
    let lessons = persist(state)?.lessons();
    let in_force = lessons.selection_in_force().await.map_err(failed)?;
    Ok(Json(SelectionFits {
        switched_on: LabelSettings::in_force(&state.in_force).fitted_models,
        in_force: in_force.map(|fit| fit.fit_id),
        used_here: state.lesson_cache.load().relevance.fit_in_force(),
        fits: lessons.selection_fits(limit).await.map_err(failed)?,
    }))
}

pub async fn get_selection(
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<SelectionFits>, StatusCode> {
    fits(&state, asked.limit.unwrap_or(FITS).clamp(1, MOST_FITS)).await
}

type Refusal = (StatusCode, Json<Value>);

fn refuse(status: StatusCode, why: &str) -> Refusal {
    (status, Json(json!({ "error": why })))
}

fn not_done(status: StatusCode) -> Refusal {
    refuse(
        status,
        "mike could not read or change its database; try again",
    )
}

fn where_it_is_kept(state: &AppState) -> Result<&PersistHandle, Refusal> {
    let persist = persist(state).map_err(not_done)?;
    match persist.active_target() {
        ActiveDbTarget::Remote => Ok(persist),
        ActiveDbTarget::LocalFallback => {
            Err(refuse(StatusCode::SERVICE_UNAVAILABLE, NOT_KEPT_HERE))
        }
    }
}

pub async fn post_take_back(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<TakeBack>,
) -> Result<Json<SelectionFits>, Refusal> {
    if spa_origin(&headers, &state).is_none() {
        return Err(refuse(StatusCode::FORBIDDEN, FROM_THE_PAGE_ONLY));
    }
    let why = body.why.trim();
    if why.is_empty() {
        return Err(refuse(StatusCode::BAD_REQUEST, "say why it is taken out"));
    }
    let persist = where_it_is_kept(&state)?;
    let retired = Retired {
        fit_id: id,
        why: why.to_owned(),
    };
    let taken = persist
        .lessons()
        .take_back_selection_fits(&[retired], TakenBackBy::Operator)
        .await
        .map_err(|error| not_done(failed(error)))?;
    if !taken {
        return Err(refuse(StatusCode::NOT_FOUND, "this model is not in use"));
    }
    let fits_decide = LabelSettings::in_force(&state.in_force).fitted_models;
    let relevance = state.lesson_cache.load().relevance.clone();
    reload_selection(&relevance, persist, fits_decide).await;
    fits(&state, FITS).await.map_err(not_done)
}

#[cfg(test)]
#[path = "lesson_selection_tests.rs"]
mod tests;
