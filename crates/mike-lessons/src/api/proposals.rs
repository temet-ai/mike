use crate::store::persistence::lessons_repo::LessonsPersist as _;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use std::collections::BTreeMap;

use crate::api::eval::labels::spa_origin;
use crate::lesson_evidence::reviews;
use crate::lesson_proposer::proposal_order;
use crate::llm::decisions::proposal_queue::{self, Suggested, Verdict};
use crate::state::AppState;
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons::placement_proposals::{
    PlacementDecision, PlacementProposalRow, ProposalProjectRow,
};

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn unavailable() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "session persistence is disabled; lesson proposals are not available",
    )
}

fn persist_failed(e: &PersistError) -> Response {
    error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

#[derive(Debug, Serialize)]
struct ProjectsResponse {
    projects: Vec<ProposalProjectRow>,
    undecided: i64,
}

pub async fn list_projects(State(state): State<AppState>) -> Response {
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    match persist.lessons().list_proposal_projects().await {
        Ok(projects) => {
            let undecided = projects.iter().map(|p| p.undecided).sum();
            Json(ProjectsResponse {
                projects,
                undecided,
            })
            .into_response()
        }
        Err(e) => persist_failed(&e),
    }
}

#[derive(Debug, Deserialize)]
pub struct ProjectParams {
    project: Uuid,
    sort: Option<String>,
}

#[derive(Debug, Serialize)]
struct ProposalsResponse {
    project: Uuid,
    proposals: Vec<PlacementProposalRow>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    suggested_accept: BTreeMap<i64, f64>,
}

pub async fn list_proposals(
    State(state): State<AppState>,
    Query(params): Query<ProjectParams>,
) -> Response {
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    match persist
        .lessons()
        .list_placement_proposals(params.project)
        .await
    {
        Ok(mut proposals) => {
            let mut suggested = Suggested::default();
            if params.sort.as_deref() == Some("suggested") {
                let env = state.decision_env();
                suggested = proposal_order::cached(env.as_ref(), &proposals);
                proposal_order::spawn_fill(env, &proposals);
            }
            let shown = proposal_order::arrange(&mut proposals, &suggested.accept, Utc::now());
            let visible = proposal_queue::visible_guesses(&shown);
            proposal_queue::spawn_record(persist, proposal_order::KIND, shown, suggested.attempts);
            Json(ProposalsResponse {
                project: params.project,
                proposals,
                suggested_accept: visible,
            })
            .into_response()
        }
        Err(e) => persist_failed(&e),
    }
}

#[derive(Debug, Deserialize)]
pub struct DecisionBody {
    decision: String,
    #[serde(default)]
    reason: Option<String>,
}

const DUPLICATE: &str = "duplicate";
const DECLINE_REASONS: [&str; 4] = [DUPLICATE, "wrong_home", "wording", "not_useful"];

fn verdict_of(decision: PlacementDecision, reason: Option<&str>) -> Option<Verdict> {
    match decision {
        PlacementDecision::Accepted => Some(Verdict::Accepted),
        PlacementDecision::Declined if reason == Some(DUPLICATE) => Some(Verdict::Duplicate),
        PlacementDecision::Declined => Some(Verdict::Rejected),
        PlacementDecision::Cleared => None,
    }
}

fn parse_decision(code: &str) -> Option<PlacementDecision> {
    match code {
        "accept" => Some(PlacementDecision::Accepted),
        "decline" => Some(PlacementDecision::Declined),
        "clear" => Some(PlacementDecision::Cleared),
        _ => None,
    }
}

pub async fn decide(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(lesson_id): Path<i64>,
    Json(body): Json<DecisionBody>,
) -> Response {
    if spa_origin(&headers, &state).is_none() {
        return error(
            StatusCode::FORBIDDEN,
            "proposal decisions are made from the mike web app only",
        );
    }
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    let Some(decision) = parse_decision(&body.decision) else {
        return error(
            StatusCode::BAD_REQUEST,
            "decision must be accept, decline or clear",
        );
    };
    let reason = body.reason.as_deref();
    if reason.is_some_and(|r| !DECLINE_REASONS.contains(&r)) {
        return error(
            StatusCode::BAD_REQUEST,
            format!("reason must be one of {DECLINE_REASONS:?}"),
        );
    }
    match persist
        .lessons()
        .set_placement_decision(lesson_id, decision)
        .await
    {
        Ok(true) => {
            if let Some(verdict) = verdict_of(decision, reason) {
                proposal_order::record_operator_decision(persist, lesson_id, verdict).await;
            }
            reviews::placement(persist, lesson_id, decision, reason).await;
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => error(
            StatusCode::NOT_FOUND,
            "no rule or agent proposal with that id",
        ),
        Err(e) => persist_failed(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decision_codes_map_to_stored_decisions() {
        assert_eq!(parse_decision("accept"), Some(PlacementDecision::Accepted));
        assert_eq!(parse_decision("decline"), Some(PlacementDecision::Declined));
        assert_eq!(parse_decision("clear"), Some(PlacementDecision::Cleared));
    }

    #[test]
    fn a_decline_is_a_rejection_unless_it_is_called_a_duplicate() {
        let declined = PlacementDecision::Declined;
        assert_eq!(verdict_of(declined, None), Some(Verdict::Rejected));
        assert_eq!(
            verdict_of(declined, Some(DUPLICATE)),
            Some(Verdict::Duplicate)
        );
        assert_eq!(verdict_of(PlacementDecision::Cleared, None), None);
    }

    #[test]
    fn unknown_decision_code_is_rejected() {
        assert_eq!(parse_decision("approve"), None);
    }
}
