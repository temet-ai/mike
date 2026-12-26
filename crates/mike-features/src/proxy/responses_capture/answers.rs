use std::time::Duration;

use crate::analysis::phrase_point;
use crate::llm::decisions::record::DecisionSubject;
use crate::state::AppState;
use crate::store::models::{Diagnostic, InterceptedRequest, RequestStatus};
use crate::store::persistence::request_record_parts::held_text;
use crate::store::updater::CompletedResponse;

const REFINE_WAIT: Duration = Duration::from_secs(1);

pub(super) async fn diagnose(host: &AppState, request: &mut InterceptedRequest) {
    if request.status != RequestStatus::Complete {
        return;
    }
    let registry = host
        .store
        .read()
        .await
        .analysis_wired()
        .map(|(registry, _)| registry.load_full());
    let Some(registry) = registry else {
        return;
    };
    let text = held_text(request);
    let found = registry.run(&text);
    if !found.is_empty() {
        request.diagnostics = without_excused(host, request, &text, found).await;
    }
}

async fn without_excused(
    host: &AppState,
    request: &InterceptedRequest,
    text: &str,
    found: Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    let decider = host
        .decision_env()
        .and_then(|env| env.decider(phrase_point::POINT));
    let Some(decider) = decider else {
        return found;
    };
    let subject = DecisionSubject {
        request_id: i64::try_from(request.id.as_u64()).ok(),
        ..DecisionSubject::default()
    };
    let asked = phrase_point::refine(&decider, text, &found, subject);
    match tokio::time::timeout(REFINE_WAIT, asked).await {
        Ok(Some(excuses)) => phrase_point::keep(found, &excuses),
        Ok(None) | Err(_) => found,
    }
}

pub(super) async fn harvest(host: &AppState, request: &InterceptedRequest, cwd: Option<&str>) {
    if request.stop_reason.as_deref() != Some("end_turn") {
        return;
    }
    let (Some(persist), Ok(row_id)) = (host.persist(), i64::try_from(request.id.as_u64())) else {
        return;
    };
    let hook = host
        .lesson_hooks()
        .response_hook(&host.config(), Some(host.in_force.toggles().harvester));
    if let Some(hook) = hook {
        hook.on_response(CompletedResponse {
            persist,
            request_id: request.id,
            request_id_i64: row_id,
            project_path: cwd.unwrap_or_default(),
            session_uuid: &request.session_id,
            text: &held_text(request),
        })
        .await;
    }
}
