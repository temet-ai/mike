use crate::store::persistence::proxy_repo::ProxyPersist as _;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use std::time::Instant;

use axum::response::Response;
use bytes::Bytes;
use serde_json::Value;

use crate::compose_prompt;
use crate::error::ProxyError;
use crate::state::AppState;
use crate::store::models::{ReminderSource, RequestId, SystemReminder};

use super::carried::CarriedReminders;
use super::{ForwardOutcome, PipelineResult};

pub async fn finalize_and_respond(
    state: AppState,
    handler_start: Instant,
    pipeline: PipelineResult,
    forwarded: ForwardOutcome,
) -> Result<Response, ProxyError> {
    let PipelineResult {
        request_id,
        session_id,
        session_toggles,
        in_flight_guard,
        streaming_model,
        injected_reminders,
        observed_composition_applied,
        composed_system_text,
        carrier_eligible,
        awaited_answer,
        ..
    } = pipeline;
    let ForwardOutcome {
        upstream_resp,
        status,
        resp_headers,
        is_sse_response,
        upstream_url,
        forwarded_headers_for_correction,
        upstream_body_for_correction,
    } = forwarded;

    if !injected_reminders.is_empty() {
        let confirmed = crate::observability::spans::spawn_tracked(
            &state.tracker,
            confirm_reminder_deliveries(
                state.clone(),
                request_id,
                session_id.clone(),
                status,
                upstream_body_for_correction.clone(),
                injected_reminders,
            ),
        );
        if let Err(error) = confirmed.await {
            tracing::warn!(%request_id, %error, "confirming what an answered request carried did not finish");
        }
    }

    if carrier_eligible && status.is_success() {
        spawn_push_carrier_stamp(&state, &session_id, request_id, handler_start);
    }

    confirm_composition_alteration(
        &state,
        &session_id,
        observed_composition_applied,
        composed_system_text.as_deref(),
        status,
        upstream_body_for_correction.as_ref(),
    )
    .await;

    let stored_resp_headers: Vec<(String, String)> =
        crate::extract::headers::captured_header_pairs(&resp_headers);

    let upstream_request_id: Option<String> = resp_headers
        .get("request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
        .map(String::from);

    super::super::response::forward(super::super::response::ResponseCtx {
        state,
        request_id,
        status,
        stored_resp_headers,
        upstream_request_id,
        session_toggles,
        upstream_resp,
        upstream_url,
        forwarded_headers_for_correction,
        upstream_body_for_correction,
        session_id,
        in_flight_guard,
        handler_start,
        streaming_model,
        resp_headers,
        is_sse_response,
        awaited_answer,
    })
    .await
}

fn spawn_push_carrier_stamp(
    state: &AppState,
    session_id: &str,
    request_id: RequestId,
    handler_start: Instant,
) {
    let Some(persist) = state.persist.clone() else {
        return;
    };
    let Ok(session_uuid) = session_id.parse::<uuid::Uuid>() else {
        return;
    };
    let started_at = chrono::Utc::now()
        - chrono::Duration::from_std(handler_start.elapsed()).unwrap_or_default();
    let db_request_id = request_id.as_u64() as i64;
    if persist.defer_until_request_row(
        db_request_id,
        "push carrier stamp",
        move |handle, row_id| async move {
            handle
                .proxy()
                .stamp_push_carriers(session_uuid, row_id, started_at)
                .await
                .map(|_| ())
        },
    ) {
        return;
    }
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        if let Err(error) = persist
            .proxy()
            .stamp_push_carriers(session_uuid, db_request_id, started_at)
            .await
        {
            tracing::warn!(%error, session_id = %session_uuid, db_request_id, "failed to stamp the request that carried pushed items");
        }
    });
}

async fn confirm_reminder_deliveries(
    state: AppState,
    request_id: RequestId,
    session_id: String,
    status: reqwest::StatusCode,
    forwarded_bytes: Bytes,
    mut injected_reminders: CarriedReminders,
) {
    let db_request_id = request_id.as_u64() as i64;
    let delivered = injected_reminders.take_delivered(|reminder| {
        status.is_success()
            && crate::reminders::appender::payload_present_in_last_user_message(
                &forwarded_bytes,
                &reminder.payload,
            )
    });
    for reminder in injected_reminders.iter() {
        log_undelivered_reminder(request_id, &session_id, status, reminder);
    }
    injected_reminders.not_delivered(status).await;
    for reminder in &delivered {
        confirm_delivered_reminder(&state, request_id, db_request_id, reminder).await;
    }
}

async fn confirm_delivered_reminder(
    state: &AppState,
    request_id: RequestId,
    db_request_id: i64,
    reminder: &SystemReminder,
) {
    let ReminderSource::Steerer {
        kind,
        intervention_uuid,
        ..
    } = &reminder.source
    else {
        return;
    };
    let Some(persist) = &state.persist else {
        return;
    };
    let uuid = intervention_uuid.to_string();
    if persist.defer_until_request_row(
        db_request_id,
        "steerer delivery stamp",
        |handle, row_id| async move {
            handle
                .steerer()
                .steering_backfill_delivered_request_id(&uuid, row_id)
                .await
                .map(|_| ())
        },
    ) {
        return;
    }
    let result = persist
        .steerer()
        .steering_backfill_delivered_request_id(intervention_uuid, db_request_id)
        .await;
    log_delivery_confirm_result(request_id, kind, intervention_uuid, result);
}

fn log_delivery_confirm_result(
    request_id: RequestId,
    kind: &str,
    intervention_uuid: &str,
    result: Result<bool, crate::store::persistence::PersistError>,
) {
    match result {
        Ok(true) => log_delivery_confirmed(request_id, kind, intervention_uuid),
        Ok(false) => log_delivery_confirm_no_match(request_id, kind, intervention_uuid),
        Err(e) => log_delivery_confirm_failed(request_id, kind, intervention_uuid, e),
    }
}

fn log_delivery_confirmed(request_id: RequestId, kind: &str, intervention_uuid: &str) {
    tracing::debug!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        "steering reminder delivery confirmed (payload verified in forwarded body)"
    );
}

fn log_delivery_confirm_no_match(request_id: RequestId, kind: &str, intervention_uuid: &str) {
    tracing::trace!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        "steering reminder delivery confirm: no matching intervention row"
    );
}

fn log_delivery_confirm_failed(
    request_id: RequestId,
    kind: &str,
    intervention_uuid: &str,
    e: crate::store::persistence::PersistError,
) {
    tracing::warn!(
        %request_id,
        %intervention_uuid,
        kind = %kind,
        error = %e,
        "steering reminder delivery confirm failed"
    );
}

fn log_undelivered_reminder(
    request_id: RequestId,
    session_id: &str,
    status: reqwest::StatusCode,
    reminder: &SystemReminder,
) {
    if status.is_success() {
        log_reminder_claimed_but_absent(request_id, session_id, reminder);
    } else {
        log_reminder_upstream_rejected(request_id, session_id, status, reminder);
    }
}

fn log_reminder_claimed_but_absent(
    request_id: RequestId,
    session_id: &str,
    reminder: &SystemReminder,
) {
    tracing::warn!(
        request_id = %request_id,
        session_id = %session_id,
        source = ?reminder.source,
        "steerer reminder inject reported success but payload absent from forwarded body — requeueing"
    );
}

fn log_reminder_upstream_rejected(
    request_id: RequestId,
    session_id: &str,
    status: reqwest::StatusCode,
    reminder: &SystemReminder,
) {
    tracing::debug!(
        request_id = %request_id,
        session_id = %session_id,
        source = ?reminder.source,
        status = status.as_u16(),
        "steerer reminder delivery unconfirmed (upstream non-2xx) — requeueing"
    );
}

async fn confirm_composition_alteration(
    state: &AppState,
    session_id: &str,
    observed_composition_applied: bool,
    composed_system_text: Option<&str>,
    status: reqwest::StatusCode,
    forwarded_bytes: &[u8],
) {
    if !observed_composition_applied {
        return;
    }
    let Some(expected_text) = composed_system_text else {
        return;
    };
    let forwarded_matches = serde_json::from_slice::<Value>(forwarded_bytes)
        .ok()
        .and_then(|v| compose_prompt::stage::system_block_text(&v, 2))
        .is_some_and(|actual| actual == expected_text);
    if !forwarded_matches || !status.is_success() {
        return;
    }
    let Some(persist) = &state.persist else {
        return;
    };
    if let Err(e) = persist
        .unless_away(persist.mark_session_prompt_alteration_used(session_id))
        .await
    {
        tracing::warn!(
            session_id = %session_id,
            error = %e,
            "ledger main-row alteration_used stamp failed"
        );
    }
}
