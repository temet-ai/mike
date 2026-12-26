use crate::store::persistence::lessons_repo::LessonsPersist as _;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};

use super::{Paged, clamp_limit, clamp_offset};
use crate::api::eval::labels::spa_origin;
use crate::api::handlers::lesson_error;
use crate::api::lesson_filing::decisions_are_kept;
use crate::lesson_evidence::reviews;
use crate::llm::decisions::point::record_outcome;
use crate::state::AppState;
use crate::store::persistence::lesson_relations::{LessonRelationRow, RelationDecisionOutcome};
use crate::web_base::{persist_error_response, persist_unavailable_response};

const OUTCOME_SOURCE: &str = "operator_relation_decision";

#[derive(Debug, Serialize)]
pub struct LessonRelationDto {
    pub id: i64,
    pub uuid: String,
    pub from_lesson_id: i64,
    pub from_lesson_text: String,
    pub from_lesson_created_at: String,
    pub to_lesson_id: i64,
    pub to_lesson_text: String,
    pub to_lesson_created_at: String,
    pub kind: String,
    pub method: String,
    pub status: String,
    pub candidate_distance: Option<f64>,
    pub evidence_json: serde_json::Value,
    pub proposer_model: Option<String>,
    pub proposer_rationale: Option<String>,
    pub adjudicator_model: Option<String>,
    pub adjudicator_agrees: Option<bool>,
    pub adjudicator_rationale: Option<String>,
    pub detector_version: String,
    pub proposed_at: String,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
    pub created_at: String,
}

impl From<LessonRelationRow> for LessonRelationDto {
    fn from(r: LessonRelationRow) -> Self {
        Self {
            id: r.id,
            uuid: r.uuid.to_string(),
            from_lesson_id: r.from_lesson_id,
            from_lesson_text: r.from_lesson_text,
            from_lesson_created_at: r.from_lesson_created_at.to_rfc3339(),
            to_lesson_id: r.to_lesson_id,
            to_lesson_text: r.to_lesson_text,
            to_lesson_created_at: r.to_lesson_created_at.to_rfc3339(),
            kind: r.kind,
            method: r.method,
            status: r.status,
            candidate_distance: r.candidate_distance,
            evidence_json: r.evidence_json,
            proposer_model: r.proposer_model,
            proposer_rationale: r.proposer_rationale,
            adjudicator_model: r.adjudicator_model,
            adjudicator_agrees: r.adjudicator_agrees,
            adjudicator_rationale: r.adjudicator_rationale,
            detector_version: r.detector_version,
            proposed_at: r.proposed_at.to_rfc3339(),
            decided_at: r.decided_at.map(|t| t.to_rfc3339()),
            decided_by: r.decided_by,
            created_at: r.created_at.to_rfc3339(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct LessonRelationsListParams {
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

pub async fn list_lesson_relations(
    State(state): State<AppState>,
    Query(params): Query<LessonRelationsListParams>,
) -> Result<Json<Paged<LessonRelationDto>>, Response> {
    let Some(handle) = state.persist() else {
        return Err(persist_unavailable_response());
    };
    let project_id = match params.project.filter(|p| !p.trim().is_empty()) {
        Some(selector) => Some(
            handle
                .select_project_id(&selector, handle.host_machine())
                .await
                .map_err(crate::web_base::selection_response)?,
        ),
        None => None,
    };
    let filter = crate::store::persistence::lesson_relations::LessonRelationsFilter {
        project_id,
        kind: params.kind,
        status: params.status,
        limit: clamp_limit(params.limit),
        offset: clamp_offset(params.offset),
    };
    let (total_count, rows) = handle
        .lessons()
        .list_relations(&filter)
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "list_lesson_relations: query failed");
            persist_error_response(e)
        })?;
    Ok(Json(Paged {
        items: rows.into_iter().map(LessonRelationDto::from).collect(),
        total_count,
        limit: filter.limit,
        offset: filter.offset,
    }))
}

enum RelationDecisionError {
    NotFound,
    WrongStatus(String),
}

fn relation_decision_dto(
    outcome: RelationDecisionOutcome,
) -> Result<LessonRelationDto, RelationDecisionError> {
    match outcome {
        RelationDecisionOutcome::NotFound => Err(RelationDecisionError::NotFound),
        RelationDecisionOutcome::WrongStatus(status) => {
            Err(RelationDecisionError::WrongStatus(status))
        }
        RelationDecisionOutcome::Decided(row) => Ok(LessonRelationDto::from(*row)),
    }
}

fn decider_of(headers: &HeaderMap, state: &AppState) -> &'static str {
    if spa_origin(headers, state).is_some() {
        reviews::OPERATOR
    } else {
        reviews::SESSION
    }
}

async fn keep_as_evidence(
    handle: &crate::store::persistence::PersistHandle,
    outcome: &RelationDecisionOutcome,
    (decided_by, confirmed, right): (&str, bool, Option<&str>),
) {
    let RelationDecisionOutcome::Decided(row) = outcome else {
        return;
    };
    if decided_by != reviews::OPERATOR {
        return;
    }
    reviews::related(handle, row, confirmed, right).await;
    let record_id = row.evidence_json.get("decision_record_id");
    if let Some(record_id) = record_id.and_then(serde_json::Value::as_i64) {
        let label = if confirmed { "right" } else { "wrong" };
        let detail = serde_json::json!({ "relation_decision": label, "right_kind": right });
        record_outcome(handle, record_id, label, OUTCOME_SOURCE, detail).await;
    }
}

fn relation_decision_error_response(error: RelationDecisionError) -> Response {
    match error {
        RelationDecisionError::NotFound => {
            lesson_error(StatusCode::NOT_FOUND, "relation not found")
        }
        RelationDecisionError::WrongStatus(status) => lesson_error(
            StatusCode::CONFLICT,
            &format!("relation is already {status}"),
        ),
    }
}

pub async fn confirm_lesson_relation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(relation_id): Path<i64>,
) -> Result<Json<LessonRelationDto>, Response> {
    let Some(handle) = state.persist() else {
        return Err(persist_unavailable_response());
    };
    decisions_are_kept(handle).map_err(|e| *e)?;
    let decided_by = decider_of(&headers, &state);
    let outcome = handle
        .lessons()
        .confirm_relation(relation_id, decided_by)
        .await
        .map_err(|e| {
            tracing::warn!(relation_id, error = %e, "confirm_lesson_relation: query failed");
            persist_error_response(e)
        })?;
    keep_as_evidence(handle, &outcome, (decided_by, true, None)).await;
    relation_decision_dto(outcome)
        .map(Json)
        .map_err(relation_decision_error_response)
}

#[derive(Debug, Default, Deserialize)]
pub struct RejectedRelation {
    #[serde(default)]
    pub right_kind: Option<String>,
}

const KINDS: [&str; 5] = [
    crate::lesson_relations::KIND_SUPERSEDES,
    crate::lesson_relations::KIND_REFINES,
    crate::lesson_relations::KIND_RECURS,
    crate::lesson_relations::KIND_CONTRADICTS,
    crate::lesson_relations::decide::UNRELATED,
];

pub async fn reject_lesson_relation(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(relation_id): Path<i64>,
    body: Option<Json<RejectedRelation>>,
) -> Result<Json<LessonRelationDto>, Response> {
    let Some(handle) = state.persist() else {
        return Err(persist_unavailable_response());
    };
    let right = body.and_then(|Json(body)| body.right_kind);
    if right.as_deref().is_some_and(|kind| !KINDS.contains(&kind)) {
        return Err(lesson_error(
            StatusCode::BAD_REQUEST,
            &format!("right_kind must be one of {KINDS:?}"),
        ));
    }
    decisions_are_kept(handle).map_err(|e| *e)?;
    let decided_by = decider_of(&headers, &state);
    let outcome = handle
        .lessons()
        .reject_relation(relation_id, decided_by)
        .await
        .map_err(|e| {
            tracing::warn!(relation_id, error = %e, "reject_lesson_relation: query failed");
            persist_error_response(e)
        })?;
    keep_as_evidence(handle, &outcome, (decided_by, false, right.as_deref())).await;
    relation_decision_dto(outcome)
        .map(Json)
        .map_err(relation_decision_error_response)
}
