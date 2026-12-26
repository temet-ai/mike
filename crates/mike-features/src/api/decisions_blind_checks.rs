use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::api::labels_kept::labels_are_kept;
use crate::base_state::BaseState;
use crate::decisions_view::label;
use crate::point_evidence::blind::{self, Standing, Tally, Unanswered};
use crate::point_evidence::shown::{Shown, shown};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::turn_examples::unsettled::with_the_open_calls;
use crate::web_base::spa_origin::spa_origin;

const PAGE_ONLY: &str = "The facts of a check are shown on mike's own page only.";
const NOT_A_REVIEWER: &str = "This session cannot answer a check. It has to be an interactive session that a person types in, and mike has to have captured a prompt of it.";
const LEFT_OUT: &str =
    "This session is left out of what mike learns from, so it cannot answer a check.";
const GONE: &str = "This check can no longer be used, because its session or its decision is left out of what mike learns from.";

type Refusal = (StatusCode, Json<Value>);
type Answer = Result<Json<Value>, Refusal>;

fn refuse(status: StatusCode, error: impl Into<String>) -> Refusal {
    (status, Json(json!({ "error": error.into() })))
}

fn failed(error: &PersistError) -> Refusal {
    refuse(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

fn persisted(base: &BaseState) -> Result<&PersistHandle, Refusal> {
    base.persist()
        .ok_or_else(|| refuse(StatusCode::SERVICE_UNAVAILABLE, "decisions are not stored"))
}

fn where_labels_are_kept(persist: &PersistHandle) -> Result<(), Refusal> {
    labels_are_kept(persist).map_err(|why| refuse(StatusCode::SERVICE_UNAVAILABLE, why))
}

#[derive(Debug, Clone, Deserialize)]
pub struct DrawBody {
    pub point: String,
    pub session_id: Uuid,
}

fn path_of(key: Uuid) -> String {
    format!("/decisions/check/{key}")
}

fn no_such_check() -> Refusal {
    refuse(StatusCode::NOT_FOUND, "There is no such check.")
}

fn counted(tally: &Tally) -> Value {
    json!({
        "point": tally.point, "label": label(&tally.point),
        "drawn": tally.drawn, "answered": tally.answered, "unsure": tally.unsure,
    })
}

pub async fn get_tally(State(base): State<BaseState>) -> Answer {
    let points = blind::tally(persisted(&base)?)
        .await
        .map_err(|e| failed(&e))?;
    let points: Vec<Value> = points.iter().map(counted).collect();
    Ok(Json(json!({ "points": points })))
}

pub async fn get_reviewers(State(base): State<BaseState>) -> Answer {
    let sessions = blind::reviewers(persisted(&base)?)
        .await
        .map_err(|e| failed(&e))?;
    Ok(Json(json!({ "sessions": sessions })))
}

pub(crate) async fn drawn(
    persist: &PersistHandle,
    point: &str,
    session: Uuid,
) -> Result<Value, Refusal> {
    where_labels_are_kept(persist)?;
    let reviewer = blind::may_review(persist, session).await;
    match reviewer.map_err(|e| failed(&e))? {
        Some(reviewer) if reviewer.is_allowed => {}
        Some(reviewer) if reviewer.is_left_out => {
            return Err(refuse(StatusCode::CONFLICT, LEFT_OUT));
        }
        _ => return Err(refuse(StatusCode::CONFLICT, NOT_A_REVIEWER)),
    }
    let drawn = blind::draw(persist, point, session)
        .await
        .map_err(|e| failed(&e))?;
    let Some(drawn) = drawn else {
        return Err(refuse(
            StatusCode::NOT_FOUND,
            format!("No decision of \"{}\" is left to check.", label(point)),
        ));
    };
    Ok(json!({
        "number": drawn.number, "key": drawn.key, "point": point, "path": path_of(drawn.key),
    }))
}

pub async fn post_draw(State(base): State<BaseState>, Json(body): Json<DrawBody>) -> Answer {
    drawn(persisted(&base)?, &body.point, body.session_id)
        .await
        .map(Json)
}

fn line(check: &Unanswered) -> Value {
    json!({
        "number": check.number, "key": check.key, "point": check.point, "label": label(&check.point),
        "drawn_at": check.drawn_at, "closes_at": check.closes_at,
        "session": {
            "id": check.session_uuid, "name": check.session_name, "project": check.session_project,
        },
    })
}

pub async fn get_unanswered(State(base): State<BaseState>) -> Answer {
    let checks = blind::unanswered(persisted(&base)?)
        .await
        .map_err(|e| failed(&e))?;
    let checks: Vec<Value> = checks.iter().map(line).collect();
    Ok(Json(json!({ "checks": checks })))
}

async fn opened(persist: &PersistHandle, key: Uuid) -> Result<Shown, Refusal> {
    where_labels_are_kept(persist)?;
    let opened = blind::open(persist, key).await.map_err(|e| failed(&e))?;
    let Some(opened) = opened else {
        let was_drawn = blind::was_drawn(persist, key).await;
        return Err(if was_drawn.map_err(|e| failed(&e))? {
            refuse(StatusCode::GONE, GONE)
        } else {
            no_such_check()
        });
    };
    let opened = with_the_open_calls(persist, opened).await;
    let opened = opened.map_err(|e| failed(&e))?;
    let label = label(&opened.point);
    Ok(shown(opened, label))
}

pub async fn post_open(
    State(base): State<BaseState>,
    Path(key): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Shown>, Refusal> {
    if spa_origin(&headers, &base.config).is_none() {
        return Err(refuse(StatusCode::FORBIDDEN, PAGE_ONLY));
    }
    opened(persisted(&base)?, key).await.map(Json)
}

async fn stands(persist: &PersistHandle, key: Uuid) -> Result<Standing, Refusal> {
    where_labels_are_kept(persist)?;
    let found = blind::state(persist, key).await.map_err(|e| failed(&e))?;
    found.ok_or_else(no_such_check)
}

pub async fn get_state(
    State(base): State<BaseState>,
    Path(key): Path<Uuid>,
) -> Result<Json<Standing>, Refusal> {
    stands(persisted(&base)?, key).await.map(Json)
}

#[cfg(test)]
#[path = "decisions_blind_checks_tests.rs"]
mod tests;
