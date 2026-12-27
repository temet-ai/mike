use std::sync::Arc;

use axum::http::request::Parts;
use bytes::Bytes;
use serde_json::Value;

use crate::compose_prompt;
use crate::error::ProxyError;
use crate::feature_toggles::ResolvedToggles;
use crate::injected_replay::attempts::AwaitedAnswer;
use crate::llm::decisions::asked_for::{self, AskedFor};
use crate::session_state::client_model;
use crate::state::AppState;
use crate::store::models::RequestId;

use super::capture_register::{self, CaptureAndRegisterArgs, CaptureAndRegisterOutcome};
use super::guards::{self, ComposeAndGuardArgs, ComposeAndGuardOutcome};
use super::mutation_stages::{self, MutationOutcome, MutationStageParams};
use super::{AcceptedRequest, PipelineOutcome, PipelineResult};

async fn shape_request(
    state: &AppState,
    accepted: &AcceptedRequest,
    request_id: RequestId,
) -> MutationOutcome {
    let signals = &accepted.signals;
    emit_header_capture_shed_if_needed(
        state,
        request_id,
        &signals.session_id,
        signals.dropped_header_count,
        signals.dropped_header_bytes,
    );
    let model = signals.model.as_deref();
    if !signals.mutation_exempt {
        let has_agent_id = signals.claude_code_agent_id.is_some();
        let lane = (&signals.turn_origin, has_agent_id);
        client_model::seen(&signals.session_id, lane, model);
    }
    let started = std::time::Instant::now();
    let stages = mutation_stages::run_mutation_stages(MutationStageParams {
        state,
        body_bytes: &accepted.body_bytes,
        session_toggles: &accepted.session_toggles,
        signals,
        request_id,
    });
    let outcome = client_model::within(&signals.session_id, model, stages).await;
    metrics::histogram!("mike_request_shaping_seconds").record(started.elapsed().as_secs_f64());
    outcome
}

pub async fn run_request_pipeline(
    state: &AppState,
    accepted: AcceptedRequest,
) -> Result<PipelineOutcome, ProxyError> {
    let request_id = RequestId::next();
    let MutationOutcome {
        place,
        post_filter_body,
        filter_applied,
        firing_rule_ids,
        injected,
        mut manifest,
        injected_reminders,
        awaited_answer,
        held,
    } = asked_for::within(
        AskedFor::Request(request_id),
        shape_request(state, &accepted, request_id),
    )
    .await;
    let AcceptedRequest {
        parts,
        body_bytes,
        mut signals,
        session_toggles,
        stored_body,
    } = accepted;

    let json_body: Option<Value> = serde_json::from_slice(&body_bytes).ok();

    signals.place = place;
    let is_count_tokens_probe = parts.uri.path().ends_with("/count_tokens");
    let compose_result = match guards::compose_and_guard(ComposeAndGuardArgs {
        state,
        post_filter_body,
        body_bytes: &body_bytes,
        signals: &signals,
        is_count_tokens_probe,
        request_id,
        manifest: &mut manifest,
        filter_applied,
        json_body: json_body.as_ref(),
        parts: &parts,
    })
    .await?
    {
        ComposeAndGuardOutcome::EarlyResponse(response) => {
            return Ok(PipelineOutcome::EarlyResponse(response));
        }
        ComposeAndGuardOutcome::Continue(result) => result,
    };
    let compose_prompt::stage::ComposeResult {
        upstream_body,
        observed_prompt_sha256,
        observed_composition_id,
        observed_composition_applied,
        observed_unknown_blocks,
        composed_system_text,
    } = compose_result;

    let carrier_eligible = is_primary_lane(&signals.turn_origin);
    let tail = match capture_register::capture_and_register(CaptureAndRegisterArgs {
        state,
        parts: &parts,
        body_bytes: &body_bytes,
        upstream_body: &upstream_body,
        request_id,
        signals,
        stored_body,
        json_body,
        observed_prompt_sha256,
        observed_composition_id,
        observed_composition_applied,
        observed_unknown_blocks,
        filter_applied,
        firing_rule_ids,
        manifest,
        injected,
        injected_reminders,
        held,
    })
    .await?
    {
        CaptureAndRegisterOutcome::EarlyResponse(response) => {
            return Ok(PipelineOutcome::EarlyResponse(response));
        }
        CaptureAndRegisterOutcome::Registered(tail) => tail,
    };

    Ok(continue_with(
        (parts, upstream_body),
        session_toggles,
        tail,
        (observed_composition_applied, composed_system_text),
        carrier_eligible,
        awaited_answer,
    ))
}

fn continue_with(
    (parts, upstream_body): (Parts, Bytes),
    session_toggles: Arc<ResolvedToggles>,
    tail: capture_register::CapturedPipelineTail,
    (observed_composition_applied, composed_system_text): (bool, Option<String>),
    carrier_eligible: bool,
    awaited_answer: Option<AwaitedAnswer>,
) -> PipelineOutcome {
    PipelineOutcome::Continue(Box::new(PipelineResult {
        parts,
        upstream_body,
        request_id: tail.request_id,
        session_id: tail.session_id,
        session_toggles,
        in_flight_guard: tail.in_flight_guard,
        streaming_model: tail.streaming_model,
        injected_reminders: tail.injected_reminders,
        observed_composition_applied,
        composed_system_text,
        carrier_eligible,
        awaited_answer,
    }))
}

fn emit_header_capture_shed_if_needed(
    state: &AppState,
    request_id: RequestId,
    session_id: &str,
    dropped_header_count: usize,
    dropped_header_bytes: usize,
) {
    if dropped_header_count == 0 && dropped_header_bytes == 0 {
        return;
    }
    crate::observability::shed::emit(
        crate::observability::shed::MemoryShedEvent {
            event: "memory.shed",
            path: crate::observability::shed::ShedPath::HeaderCapture,
            reason: crate::observability::shed::ShedReason::RejectIncoming,
            bytes: dropped_header_bytes as u64,
            limit_bytes: crate::proxy::handler::MAX_HEADER_BYTES as u64,
            request_id: Some(request_id.as_u64()),
            session_id: Some(session_id.to_string()),
            note: "header_capture_clipped",
        },
        Some(&state.event_tx),
    );
}

fn is_primary_lane(turn_origin: &crate::extract::request::TurnOrigin) -> bool {
    matches!(
        turn_origin,
        crate::extract::request::TurnOrigin::Primary
            | crate::extract::request::TurnOrigin::PrimaryFirst
    )
}

#[cfg(test)]
#[path = "request_pipeline_tests.rs"]
mod tests;
