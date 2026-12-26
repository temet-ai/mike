use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::api::eval::labels::spa_origin;
use crate::api::handlers::lesson_error;
use crate::api::labels_kept::labels_are_kept;
use crate::lesson_evidence::author::AUDIENCES;
use crate::lesson_evidence::reviews;
use crate::lesson_evidence::subjects::subjects;
use crate::lesson_proposer::topics::normalise_topic;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::filing::LessonChange;
use crate::store::persistence::lessons::topic_merges::{ListedMerge, MergeLesson};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::web_base::{persist_error_response, persist_unavailable_response};

const FROM_APP_ONLY: &str = "lessons are filed by hand from the mike web app only";
const NOT_KEPT_HERE: &str = "mike runs on its local fallback database, because the shared one could not be reached when it started. A decision about a lesson is not copied back from there, so nothing was stored. Do it again when mike has been restarted with the shared database in reach.";
const MOST_MERGES: i64 = 200;

type Refused = Box<Response>;

fn persisted(state: &AppState) -> Result<&PersistHandle, Refused> {
    state
        .persist()
        .ok_or_else(|| Box::new(persist_unavailable_response()))
}

pub fn decisions_are_kept(persist: &PersistHandle) -> Result<(), Refused> {
    labels_are_kept(persist)
        .map_err(|_| Box::new(lesson_error(StatusCode::SERVICE_UNAVAILABLE, NOT_KEPT_HERE)))
}

fn by_the_operator<'a>(
    state: &'a AppState,
    headers: &HeaderMap,
) -> Result<&'a PersistHandle, Refused> {
    if spa_origin(headers, state).is_none() {
        return Err(Box::new(lesson_error(StatusCode::FORBIDDEN, FROM_APP_ONLY)));
    }
    let persist = persisted(state)?;
    decisions_are_kept(persist)?;
    Ok(persist)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Filing {
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub audience: Option<String>,
}

pub fn checked(filing: Filing) -> Result<Filing, &'static str> {
    let topic = match filing.topic {
        Some(raw) => Some(normalise_topic(&raw).ok_or("`topic` must name an area of work")?),
        None => None,
    };
    if let Some(audience) = filing.audience.as_deref()
        && !AUDIENCES.contains(&audience)
    {
        return Err("`audience` must be operator or any");
    }
    if topic.is_none() && filing.audience.is_none() {
        return Err("give a `topic`, an `audience` or both");
    }
    Ok(Filing {
        topic,
        audience: filing.audience,
    })
}

pub async fn file_lesson(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(lesson_id): Path<i64>,
    Json(body): Json<Filing>,
) -> Result<Json<Value>, Response> {
    let persist = by_the_operator(&state, &headers).map_err(|e| *e)?;
    let filing = checked(body).map_err(|why| lesson_error(StatusCode::BAD_REQUEST, why))?;
    let before = subjects(persist, &[lesson_id])
        .await
        .map_err(persist_error_response)?;
    let (topic, audience) = (filing.topic.as_deref(), filing.audience.as_deref());
    let filed = persist
        .lessons()
        .file_lesson_by_hand(lesson_id, topic, audience)
        .await
        .map_err(persist_error_response)?;
    if !filed {
        return Err(lesson_error(
            StatusCode::CONFLICT,
            "no active lesson with that id, or it belongs to one stage role",
        ));
    }
    for lesson in &before {
        reviews::filed(persist, lesson, topic, audience).await;
    }
    Ok(Json(
        json!({ "id": lesson_id, "topic": topic, "audience": audience }),
    ))
}

pub async fn list_lesson_changes(
    State(state): State<AppState>,
    Path(lesson_id): Path<i64>,
) -> Result<Json<Vec<LessonChange>>, Response> {
    persisted(&state)
        .map_err(|e| *e)?
        .lessons()
        .lesson_changes(lesson_id)
        .await
        .map(Json)
        .map_err(persist_error_response)
}

#[derive(Debug, Default, Deserialize)]
pub struct MergesQuery {
    pub project: Option<Uuid>,
    pub status: Option<String>,
}

pub async fn list_topic_merges(
    State(state): State<AppState>,
    Query(query): Query<MergesQuery>,
) -> Result<Json<Vec<ListedMerge>>, Response> {
    persisted(&state)
        .map_err(|e| *e)?
        .lessons()
        .topic_merges_of(query.project, query.status.as_deref(), MOST_MERGES)
        .await
        .map(Json)
        .map_err(persist_error_response)
}

pub async fn list_topic_merge_lessons(
    State(state): State<AppState>,
    Path(merge_id): Path<i64>,
) -> Result<Json<Vec<MergeLesson>>, Response> {
    persisted(&state)
        .map_err(|e| *e)?
        .lessons()
        .lessons_of_topic_merge(merge_id)
        .await
        .map(Json)
        .map_err(persist_error_response)
}

#[derive(Debug, Deserialize)]
pub struct MergeDecision {
    pub together: bool,
}

pub async fn decide_topic_merge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(merge_id): Path<i64>,
    Json(body): Json<MergeDecision>,
) -> Result<Json<ListedMerge>, Response> {
    let persist = by_the_operator(&state, &headers).map_err(|e| *e)?;
    let decided = persist
        .lessons()
        .decide_topic_merge(merge_id, body.together, reviews::OPERATOR)
        .await
        .map_err(persist_error_response)?
        .ok_or_else(|| lesson_error(StatusCode::NOT_FOUND, "no such topic merge"))?;
    reviews::topics(persist, &decided.merge, body.together).await;
    Ok(Json(decided))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::persistence::pool_classes::PoolClasses;

    fn filing(topic: Option<&str>, audience: Option<&str>) -> Filing {
        Filing {
            topic: topic.map(str::to_owned),
            audience: audience.map(str::to_owned),
        }
    }

    #[tokio::test]
    async fn a_decision_on_the_fallback_database_is_refused_with_a_sentence() -> anyhow::Result<()>
    {
        let unreachable = sqlx::PgPool::connect_lazy("postgres://nobody@127.0.0.1:1/none")?;
        let shared = PersistHandle::from_pools(PoolClasses::single(unreachable));
        assert!(decisions_are_kept(&shared).is_ok());
        let refused = decisions_are_kept(&shared.into_local_fallback())
            .err()
            .ok_or_else(|| anyhow::anyhow!("not refused"))?;
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = axum::body::to_bytes(refused.into_body(), usize::MAX).await?;
        let said: Value = serde_json::from_slice(&body)?;
        assert_eq!(said["error"], NOT_KEPT_HERE);
        Ok(())
    }

    #[test]
    fn checked_names_a_topic_the_way_mike_does() {
        assert_eq!(
            checked(filing(Some(" Proxy Deploys "), None)),
            Ok(filing(Some("proxy-deploys"), None))
        );
    }

    #[test]
    fn checked_refuses_nothing_an_unknown_audience_and_an_empty_topic() {
        assert!(checked(filing(None, None)).is_err());
        assert!(checked(filing(None, Some("stage_role"))).is_err());
        assert!(checked(filing(Some("--"), None)).is_err());
        assert!(checked(filing(None, Some("any"))).is_ok());
    }
}
