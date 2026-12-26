use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

use crate::api::client_serves::by_deadline;
use crate::recall_injector::{self, NearMissLearning, RecallAnswer, RecallInjectorConfig, Untold};
use crate::state::AppState;

const RECALL_BUDGET: Duration = Duration::from_millis(200);

#[derive(Debug, Deserialize)]
pub struct RecallRequest {
    project: String,
    topics: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct RecallResponse {
    topics: Vec<String>,
    lesson_ids: Vec<i64>,
    text: Option<String>,
}

pub async fn post_session_recall(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<RecallRequest>,
) -> Result<Json<RecallResponse>, StatusCode> {
    if Uuid::parse_str(&id).is_err() {
        return Err(StatusCode::BAD_REQUEST);
    }
    crate::api::client_serves::require_client_serves(&state, "client_serves_recall")?;
    let toggles = state.resolve_session_toggles(&id);
    let cfg = RecallInjectorConfig {
        enabled: toggles.recall_injector,
        max_lessons_per_topic: toggles
            .features
            .get::<crate::lessons_settings::RecallOverlay>()
            .max_lessons_per_topic,
    };
    let answer = match state.persist.clone() {
        Some(persist) => {
            let deadline = Instant::now() + RECALL_BUDGET;
            let _selector = request.project;
            let project = crate::extract::signals::session_project(&state, &id).await;
            let topics = request.topics.clone();
            let learning = state.decision_env().map(|env| NearMissLearning {
                env,
                session: Uuid::parse_str(&id).ok(),
            });
            let recalled = by_deadline(deadline, async move {
                recall_injector::recall(&persist, project, &topics, &cfg, learning).await
            })
            .await;
            let Some(recalled) = recalled else {
                tracing::info!(session_id = %id, "recall: lessons not read inside the budget; the proxy recalls for this turn");
                return Ok(Json(RecallResponse {
                    topics: request.topics,
                    lesson_ids: Vec::new(),
                    text: None,
                }));
            };
            let snapshot = state.lesson_cache.load();
            let untold = Untold::of(&snapshot, project, &id, &recalled.unknown);
            let answer = recalled.answer(untold.lines());
            untold.told(&id);
            answer
        }
        None => RecallAnswer::default(),
    };
    crate::client_stages::declare_from_client(&state, &id, [crate::client_stages::RECALL]);
    Ok(Json(RecallResponse {
        topics: request.topics,
        lesson_ids: answer.lesson_ids,
        text: answer.text,
    }))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod unknown_topic_tests;
