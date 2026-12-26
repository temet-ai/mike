use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::llm::decisions::moves::{MoveFigures, NewMove};
use crate::llm::decisions::ours::claude::MODEL as CLAUDE;
use crate::llm::decisions::ours::routes::{Engine, asks_jev, engine};
use crate::local_judge::LocalAnswerSettings;
use crate::local_judge::ask::{may_leave_the_machine, refused_address};
use crate::parts::PartSettings as _;
use crate::settings::SettingsOverlay;
use crate::state::AppState;

pub const JEV: &str = "jev";
pub const CORRECTED: &str = "corrected";
const DECIDES: &str = "local_answers.decides";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveTo {
    Local,
    #[serde(alias = "claude")]
    Jev,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveRequest {
    pub to: MoveTo,
    #[serde(default)]
    pub figures: Option<MoveFigures>,
    pub source: String,
}

type Refusal = (StatusCode, Json<Value>);

fn refuse(status: StatusCode, error: impl Into<String>) -> Refusal {
    (status, Json(json!({ "error": error.into() })))
}

pub fn fault(
    request: &MoveRequest,
    settings: &LocalAnswerSettings,
    may_leave: bool,
) -> Option<String> {
    if request.to == MoveTo::Local
        && let Some(refused) = refused_address(&settings.url, may_leave)
    {
        return Some(refused);
    }
    plain_fault(request, settings).map(str::to_owned)
}

fn plain_fault(request: &MoveRequest, settings: &LocalAnswerSettings) -> Option<&'static str> {
    if request.source.trim().is_empty() {
        return Some("source must not be empty");
    }
    if request.to == MoveTo::Local && settings.machine.trim().is_empty() {
        return Some("local_answers.machine names no machine, so no local model can decide");
    }
    request.figures.and_then(|figures| figures.fault())
}

pub fn judge_of_turns(overlay: &SettingsOverlay) -> String {
    let point = crate::analysis::judge::jev::POINT;
    if asks_jev(&overlay.decisions_jev_points, point) {
        return JEV.to_owned();
    }
    match engine(point, &overlay.decisions_local_points) {
        Some(Engine::Local) => format!("local/{}", overlay.decisions_local_model),
        Some(Engine::Claude) | None => CLAUDE.to_owned(),
    }
}

pub fn is_a_judge(answerer: &str) -> bool {
    answerer == JEV || answerer.starts_with("claude/") || answerer.starts_with("local/")
}

pub async fn post_move(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<MoveRequest>,
) -> Result<Json<Value>, Refusal> {
    let (Some(persist), Some(service)) = (state.persist(), state.settings_service()) else {
        return Err(refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "persistence is disabled; nothing can be moved",
        ));
    };
    let settings = LocalAnswerSettings::in_force(&state.in_force);
    if let Some(fault) = fault(&request, &settings, may_leave_the_machine(&state.in_force)) {
        return Err(refuse(StatusCode::BAD_REQUEST, fault));
    }
    let to_local = request.to == MoveTo::Local;
    let judge = judge_of_turns(&state.in_force.settings());
    let (from_answerer, to_answerer) = if to_local {
        (judge.as_str(), settings.model.as_str())
    } else {
        (settings.model.as_str(), judge.as_str())
    };
    let new = NewMove {
        point: crate::analysis::judge::jev::POINT,
        part: CORRECTED,
        from_answerer,
        to_answerer,
        figures: request.figures,
        source: request.source.trim(),
    };
    crate::llm::decisions::store(persist)
        .insert_decision_move(&new)
        .await
        .map_err(|error| refuse(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    let source = crate::web_base::change_source::change_source_from_headers(&headers);
    service
        .set_checked(DECIDES, Value::Bool(to_local), None, &source)
        .await
        .map_err(|error| {
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("the move is recorded, but {DECIDES} was not changed: {error}"),
            )
        })?;
    Ok(Json(
        json!({ "from_answerer": from_answerer, "to_answerer": to_answerer }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(machine: &str) -> LocalAnswerSettings {
        LocalAnswerSettings {
            machine: machine.to_owned(),
            ..LocalAnswerSettings::of_rows(&Default::default())
        }
    }

    fn request(to: MoveTo) -> MoveRequest {
        MoveRequest {
            to,
            figures: None,
            source: "a test".to_owned(),
        }
    }

    #[test]
    fn a_move_needs_a_model_that_may_be_asked_and_a_source() {
        let ready = settings("omit");
        let fault = |request: &MoveRequest, settings: &LocalAnswerSettings| {
            super::fault(request, settings, false)
        };
        assert_eq!(fault(&request(MoveTo::Local), &ready), None);
        assert_eq!(fault(&request(MoveTo::Jev), &ready), None);
        assert!(fault(&request(MoveTo::Local), &settings(" ")).is_some());
        let far = LocalAnswerSettings {
            url: "http://omit:11437".to_owned(),
            ..ready.clone()
        };
        assert!(fault(&request(MoveTo::Local), &far).is_some());
        assert_eq!(super::fault(&request(MoveTo::Local), &far, true), None);
        assert_eq!(fault(&request(MoveTo::Jev), &far), None);
        let unsourced = MoveRequest {
            source: " ".to_owned(),
            ..request(MoveTo::Local)
        };
        assert!(fault(&unsourced, &ready).is_some());
    }
}
