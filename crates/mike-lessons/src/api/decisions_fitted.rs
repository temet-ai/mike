use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::llm::decisions::learning::put_in_force_by_hand;
use crate::llm::decisions::learning::run_store::{Asked, stands};
use crate::state::AppState;
use crate::store::persistence::ActiveDbTarget;
use crate::web_base::change_source::change_source_from_headers;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InForceRequest {
    pub point: String,
    pub variant: String,
    pub axis: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub artifact_id: Option<i64>,
    pub reason: String,
}

const A_BROWSER: &str = "Mozilla/";
const NOT_KEPT_HERE: &str = "nothing was changed: mike runs on its local fallback database, which is emptied when the shared one is back. Do it again when mike has been restarted with the shared database in reach.";

type Refusal = (StatusCode, Json<Value>);

fn refuse(status: StatusCode, error: impl Into<String>) -> Refusal {
    (status, Json(json!({ "error": error.into() })))
}

fn reason_of(request: &InForceRequest, headers: &HeaderMap) -> Option<String> {
    let reason = request.reason.trim();
    let program = change_source_from_headers(headers)
        .actor
        .filter(|actor| !actor.starts_with(A_BROWSER));
    (!reason.is_empty()).then(|| match program {
        Some(program) => format!("{reason} (asked through {program})"),
        None => reason.to_owned(),
    })
}

fn is_kept(target: ActiveDbTarget) -> Result<(), Refusal> {
    match target {
        ActiveDbTarget::Remote => Ok(()),
        ActiveDbTarget::LocalFallback => {
            Err(refuse(StatusCode::SERVICE_UNAVAILABLE, NOT_KEPT_HERE))
        }
    }
}

fn why_unchanged(stands: bool) -> &'static str {
    if stands {
        "that model is in force already, or none is"
    } else {
        "that model can't be used again: something it learned from was withdrawn, changed or excluded"
    }
}

pub async fn post_in_force(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<InForceRequest>,
) -> Result<Json<Value>, Refusal> {
    let persist = state.persist().ok_or_else(|| {
        refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "persistence is disabled; there are no fitted models",
        )
    })?;
    is_kept(persist.active_target())?;
    let reason = reason_of(&request, &headers)
        .ok_or_else(|| refuse(StatusCode::BAD_REQUEST, "reason must not be empty"))?;
    let asked = Asked {
        point: request.point,
        variant: request.variant,
        axis: request.axis,
        newest_example: 0,
    };
    let changed = put_in_force_by_hand(persist, &asked, request.artifact_id, &reason)
        .await
        .map_err(|error| refuse(StatusCode::BAD_REQUEST, error.to_string()))?;
    if !changed {
        let stands = match request.artifact_id {
            Some(artifact) => stands(persist, artifact).await.unwrap_or(false),
            None => true,
        };
        return Err(refuse(StatusCode::CONFLICT, why_unchanged(stands)));
    }
    Ok(Json(json!({ "in_force": request.artifact_id })))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;
    use axum::http::header::USER_AGENT;

    use super::*;

    fn request(body: Value) -> Result<InForceRequest, serde_json::Error> {
        serde_json::from_value(body)
    }

    #[test]
    fn request_without_artifact_id_is_refused_and_null_takes_the_model_out() -> anyhow::Result<()> {
        let body = json!({"point": "p", "variant": "p_v1", "axis": "a", "reason": "it is slow"});
        assert!(request(body.clone()).is_err());
        let mut out = body;
        out["artifact_id"] = Value::Null;
        assert_eq!(request(out)?.artifact_id, None);
        Ok(())
    }

    #[test]
    fn reason_names_who_asked_and_a_blank_one_is_refused() -> anyhow::Result<()> {
        let mut asked = request(json!({
            "point": "p", "variant": "p_v1", "axis": "a", "artifact_id": 7, "reason": " it is slow ",
        }))?;
        let mut headers = HeaderMap::new();
        assert_eq!(reason_of(&asked, &headers).as_deref(), Some("it is slow"));
        headers.insert(USER_AGENT, HeaderValue::from_static("curl/8"));
        assert_eq!(
            reason_of(&asked, &headers).as_deref(),
            Some("it is slow (asked through curl/8)")
        );
        headers.insert(
            USER_AGENT,
            HeaderValue::from_static("Mozilla/5.0 (X11; Linux x86_64)"),
        );
        assert_eq!(reason_of(&asked, &headers).as_deref(), Some("it is slow"));
        asked.reason = "  ".to_owned();
        assert_eq!(reason_of(&asked, &headers), None);
        Ok(())
    }

    #[test]
    fn a_change_on_the_fallback_database_is_refused() -> anyhow::Result<()> {
        assert!(is_kept(ActiveDbTarget::Remote).is_ok());
        let Err((status, Json(body))) = is_kept(ActiveDbTarget::LocalFallback) else {
            anyhow::bail!("it was let through");
        };
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["error"], NOT_KEPT_HERE);
        Ok(())
    }
}
