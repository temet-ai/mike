use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::llm::decisions::moves::{MoveFigures, NewMove};
use crate::local_judge::LocalAnswerSettings;
use crate::parts::PartSettings as _;
use crate::state::AppState;

pub const JEV: &str = "jev";
pub const CORRECTED: &str = "corrected";
const DECIDES: &str = "local_answers.decides";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveTo {
    Local,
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

pub fn fault(request: &MoveRequest, settings: &LocalAnswerSettings) -> Option<&'static str> {
    if request.source.trim().is_empty() {
        return Some("source must not be empty");
    }
    if request.to == MoveTo::Local && settings.machine.trim().is_empty() {
        return Some("local_answers.machine names no machine, so no local model can decide");
    }
    if (request.to == MoveTo::Local) == settings.decides_corrections() {
        return Some("that answerer decides it already");
    }
    request.figures.and_then(|figures| figures.fault())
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
    if let Some(fault) = fault(&request, &settings) {
        return Err(refuse(StatusCode::BAD_REQUEST, fault));
    }
    let to_local = request.to == MoveTo::Local;
    let (from_answerer, to_answerer) = if to_local {
        (JEV, settings.model.as_str())
    } else {
        (settings.model.as_str(), JEV)
    };
    let source = crate::web_base::change_source::change_source_from_headers(&headers);
    service
        .set_checked(DECIDES, Value::Bool(to_local), None, &source)
        .await
        .map_err(|error| refuse(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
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
        .map_err(|error| {
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("{DECIDES} is now {to_local}, but the move was not recorded: {error}"),
            )
        })?;
    Ok(Json(
        json!({ "from_answerer": from_answerer, "to_answerer": to_answerer }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(machine: &str, decides: bool) -> LocalAnswerSettings {
        LocalAnswerSettings {
            machine: machine.to_owned(),
            decides,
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
    fn a_move_needs_a_model_a_source_and_another_answerer_than_now() {
        let (jev_decides, local_decides) = (settings("omit", false), settings("omit", true));
        assert_eq!(fault(&request(MoveTo::Local), &jev_decides), None);
        assert_eq!(fault(&request(MoveTo::Jev), &local_decides), None);
        assert!(fault(&request(MoveTo::Local), &local_decides).is_some());
        assert!(fault(&request(MoveTo::Jev), &jev_decides).is_some());
        assert!(fault(&request(MoveTo::Local), &settings(" ", false)).is_some());
        let unsourced = MoveRequest {
            source: " ".to_owned(),
            ..request(MoveTo::Local)
        };
        assert!(fault(&unsourced, &jev_decides).is_some());
    }
}
